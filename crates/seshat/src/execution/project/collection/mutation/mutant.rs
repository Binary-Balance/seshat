// Running one mutant: write its source, run its jobs, then restore it.
use super::super::Progress;
use super::super::jobs::JobKind;
use super::super::mutation_report::{
    Mutant, MutantExecution, MutantSelection, MutantSetup, MutantTests, WorkerCheck, WorkerPhase,
};
use crate::analysis::Analysis;
use crate::assessment::TestState;
use crate::execution::{
    CommandEvidence, cancellation_signal,
    files::RegularFile,
    project::{CapturedProject, selection},
};
use serde_json::Value;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) struct MutantJob<'a> {
    pub(super) evidence: &'a Path,
    pub(super) switching: bool,
    pub(super) mutant_timeouts: &'a [u64],
    pub(super) stopped: &'a AtomicBool,
}

impl CapturedProject {
    fn replace_source(&mut self, index: usize, replacement: Option<String>) -> Result<(), String> {
        let (relative, original) = &self.sources[index];
        let path = self.directory.0.join(relative);
        RegularFile::open(&path, true)?
            .write(replacement.as_deref().unwrap_or(original).as_bytes())?;
        self.active_edit = replacement.map(|source| (index, source));
        Ok(())
    }

    pub(super) fn install_prepared_sources(&mut self, prepared: &[String]) -> Result<(), String> {
        if prepared.len() != self.sources.len() {
            return Err("prepared source count differs from captured source scope".into());
        }
        self.unchanged()?;
        for ((relative, _), source) in self.sources.iter().zip(prepared) {
            RegularFile::open(&self.directory.0.join(relative), true)?.write(source.as_bytes())?;
        }
        self.active_edit = None;
        self.active_mutant = None;
        self.prepared_sources = Some(prepared.to_vec());
        self.unchanged()
    }

    pub(super) fn run_prepared_baselines(
        &self,
        evidence: &Path,
        label: &str,
        worker: Option<usize>,
        progress: &Progress,
    ) -> (Vec<WorkerCheck>, bool) {
        let mut rows = Vec::new();
        let mut ready = true;
        for (index, setup) in self.config.setups.iter().enumerate() {
            if cancellation_signal() != 0 {
                ready = false;
                break;
            }
            let id = format!(
                "{}-{label}-baseline-{index}",
                evidence.file_name().unwrap().to_str().unwrap()
            );
            progress.phase(format_args!("{label} baseline {:?}", setup.name));
            let checked = self
                .run_job(setup, &setup.test, evidence, &id, JobKind::Test)
                .unwrap_or_else(CommandEvidence::error);
            ready &= checked.state == TestState::Passed;
            rows.push(WorkerCheck {
                setup: setup.name.clone(),
                worker,
                phase: WorkerPhase::PreparedBaseline,
                evidence: checked,
            });
            if !ready {
                break;
            }
        }
        (rows, ready)
    }

    pub(super) fn run_mutant(
        &mut self,
        analysis: &Analysis,
        mutant: &Mutant,
        job: &MutantJob<'_>,
    ) -> MutantExecution {
        let MutantJob {
            evidence,
            switching,
            mutant_timeouts,
            stopped,
        } = *job;
        let started = Instant::now();
        let source_index = mutant.source_index;
        let offset = mutant.offset;
        let runtime = analysis.scopes.iter().any(|scope| {
            !scope.implicit
                && scope.body.start as usize <= offset
                && offset < scope.body.end as usize
        });
        let declared = mutant.declared();
        let selections: Vec<_> = self
            .test_selection
            .iter()
            .map(|evidence| match evidence {
                Ok(evidence) => match evidence.select(&self.directory.0, source_index, runtime) {
                    // A declaration claims no test can detect this mutant. Skipping
                    // uncovered code would accept that claim without any evidence.
                    selection::Selection::NoCoverage if declared => {
                        selection::Selection::Full("declared-equivalent".into())
                    }
                    selection => selection,
                },
                Err(fallback) => selection::Selection::Full(fallback.reason.clone()),
            })
            .collect();
        // Extreme body replacements rarely fit the declared return type, so
        // checking them would hide pseudo-tested functions.
        let check_types = !mutant.extreme()
            && self
                .config
                .setups
                .iter()
                .any(|setup| setup.typecheck_mutants);
        let mut setups: Vec<_> = self
            .config
            .setups
            .iter()
            .map(|setup| MutantSetup::not_run(&setup.name))
            .collect();
        // With no job to run, skip writing and restoring the mutant source.
        if !check_types
            && !selections.is_empty()
            && selections
                .iter()
                .all(|choice| matches!(choice, selection::Selection::NoCoverage))
        {
            for setup in &mut setups {
                setup.tests = MutantTests::NoCoverage;
            }
            return MutantExecution {
                setups,
                execution_ms: started.elapsed().as_secs_f64() * 1000.0,
                preparation_error: None,
                restoration_error: None,
                states: vec![TestState::Passed; self.config.setups.len()],
                jobs: 0,
                can_continue: true,
            };
        }
        let prepared = if switching {
            self.unchanged().and_then(|()| {
                if self.prepared_sources.is_none() {
                    return Err("switching source was not prepared".into());
                }
                self.active_mutant = Some(mutant.id);
                Ok(())
            })
        } else {
            self.unchanged()
                .and_then(|()| {
                    let source = &self.sources[source_index].1;
                    if mutant.extreme() {
                        analysis.replace_extreme(source, mutant.local_id)
                    } else {
                        analysis.replace(source, mutant.local_id)
                    }
                })
                .and_then(|source| self.replace_source(source_index, Some(source)))
        };
        if let Err(error) = prepared {
            return MutantExecution {
                setups,
                execution_ms: started.elapsed().as_secs_f64() * 1000.0,
                preparation_error: Some(error),
                restoration_error: None,
                states: vec![TestState::ExecutionError; self.config.setups.len()],
                jobs: 0,
                can_continue: false,
            };
        }
        let mut states = Vec::new();
        let mut jobs = 0;
        let mut can_continue = true;
        for (index, setup) in self.config.setups.iter().enumerate() {
            if !check_types || !setup.typecheck_mutants {
                continue;
            }
            if stopped.load(Ordering::Relaxed) || cancellation_signal() != 0 {
                states = vec![TestState::NotRun; self.config.setups.len()];
                break;
            }
            let id = format!(
                "{}-mutant-{}-{index}-typecheck",
                evidence.file_name().unwrap().to_str().unwrap(),
                mutant.id
            );
            let mut checked = self
                .run_job(
                    setup,
                    setup.typecheck.as_ref().unwrap(),
                    evidence,
                    &id,
                    JobKind::Typecheck,
                )
                .unwrap_or_else(CommandEvidence::error);
            jobs += 1;
            // The original source passed this typecheck, so a clean rejection
            // now is the mutant's doing. Infrastructure failures stay errors.
            if checked.state == TestState::ExecutionError
                && checked
                    .job
                    .as_ref()
                    .is_some_and(|job| job.exit.is_some_and(|exit| exit != 0))
                && checked.can_continue_mutation()
            {
                checked.state = TestState::CompileError;
            }
            let rejected = checked.state != TestState::Passed;
            if rejected {
                can_continue &= checked.can_continue_mutation();
                states = vec![TestState::NotRun; self.config.setups.len()];
                states[index] = checked.state;
            }
            setups[index].typecheck = Some(checked);
            if rejected {
                break;
            }
        }
        // A typecheck rejected the mutant or did not finish, so its tests do not run.
        let skip_tests = !states.is_empty();
        for (index, setup) in self.config.setups.iter().enumerate() {
            if skip_tests {
                break;
            }
            let args = match &selections[index] {
                selection::Selection::Files { command, .. } => command,
                selection::Selection::Full(_) => &setup.test,
                // This setup's tests executed nothing in the source, so the mutant cannot
                // change their result. Other setups' coverage does not alter that.
                selection::Selection::NoCoverage => {
                    setups[index].tests = MutantTests::NoCoverage;
                    states.push(TestState::Passed);
                    continue;
                }
            };
            if stopped.load(Ordering::Relaxed) || cancellation_signal() != 0 {
                break;
            }
            let id = format!(
                "{}-{}-{}-{index}",
                evidence.file_name().unwrap().to_str().unwrap(),
                if mutant.extreme() {
                    "extreme"
                } else {
                    "mutant"
                },
                mutant.id
            );
            let mut selection = MutantSelection::Planned(selections[index].clone());
            let jobs_before = jobs;
            // A deadline can count only if the job ran to the derived limit,
            // not when a lower timeoutMs cut it short.
            let at_mutant_limit = mutant_timeouts[index] <= setup.timeout_ms;
            let limit = Duration::from_millis(mutant_timeouts[index].min(setup.timeout_ms));
            let mut observed = self
                .run_job(setup, args, evidence, &id, JobKind::Mutant(limit, stopped))
                .unwrap_or_else(CommandEvidence::error);
            jobs += observed.attempts();
            if let selection::Selection::Files { files, .. } = &selections[index]
                && observed.state != TestState::ExecutionError
                && observed.job_timed_out() == Some(false)
                && observed.can_continue_mutation()
                && !self.test_selection[index].as_ref().unwrap().verifies(
                    &self.directory.0,
                    observed.report().unwrap_or(&Value::Null),
                    files,
                )
            {
                // Never accept a filtered verdict unless the runner confirms the same tests.
                selection = MutantSelection::NotConfirmed {
                    files: files.clone(),
                    attempt: Box::new(observed),
                };
                observed = self
                    .run_job(
                        setup,
                        &setup.test,
                        evidence,
                        &format!("{id}-full"),
                        JobKind::Mutant(limit, stopped),
                    )
                    .unwrap_or_else(CommandEvidence::error);
                jobs += observed.attempts();
            }
            states.push(
                observed.assessment_state(self.config.count_timeouts_as_killed, at_mutant_limit),
            );
            can_continue &= observed.can_continue_mutation();
            let cleanup_failed = observed.cleanup_failed();
            setups[index].tests = MutantTests::Ran {
                evidence: Box::new(observed),
                selection,
                jobs: jobs - jobs_before,
            };
            if cleanup_failed {
                // Preserve pending setup rows and prevent other workers starting more jobs.
                stopped.store(true, Ordering::Relaxed);
                break;
            }
        }
        // Restore after every outcome, but never follow a rewritten source link.
        let restoration_error = if switching {
            self.active_mutant = None;
            self.unchanged().err()
        } else {
            self.replace_source(source_index, None)
                .and_then(|()| self.unchanged())
                .err()
        };
        MutantExecution {
            setups,
            execution_ms: started.elapsed().as_secs_f64() * 1000.0,
            preparation_error: None,
            restoration_error,
            states,
            jobs,
            can_continue,
        }
    }
}

#[cfg(test)]
mod tests;
