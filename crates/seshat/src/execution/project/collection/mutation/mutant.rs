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
        let switching = job.switching;
        let started = Instant::now();
        let source_index = mutant.source_index;
        let offset = mutant.offset;
        let runtime = analysis.scopes.iter().any(|scope| {
            !scope.implicit
                && scope.body.start as usize <= offset
                && offset < scope.body.end as usize
        });
        // A wholly ignored function has no entry counter. Other functions in
        // the file can still support selection, even a verified zero.
        let suppressed = !analysis.coverage_suppressions.is_empty()
            && analysis
                .owner(offset as u32)
                .is_some_and(|index| analysis.scopes[index].coverage_suppressed);
        let declared = mutant.declared();
        let selections: Vec<_> = self
            .test_selection
            .iter()
            .map(|evidence| match evidence {
                Ok(_) if suppressed => selection::Selection::Full("coverage-suppressed".into()),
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
        let mut execution = MutantExecution {
            setups,
            execution_ms: 0.0,
            preparation_error: None,
            restoration_error: None,
            states: Vec::new(),
            jobs: 0,
            can_continue: true,
        };
        if check_types {
            self.typecheck_mutant(mutant, job, &mut execution);
        }
        // A typecheck rejected the mutant or did not finish, so its tests do not run.
        if execution.states.is_empty() {
            self.test_mutant(mutant, job, &selections, &mut execution);
        }
        // Restore after every outcome, but never follow a rewritten source link.
        execution.restoration_error = if switching {
            self.active_mutant = None;
            self.unchanged().err()
        } else {
            self.replace_source(source_index, None)
                .and_then(|()| self.unchanged())
                .err()
        };
        execution.execution_ms = started.elapsed().as_secs_f64() * 1000.0;
        execution
    }

    // Runs each opted-in typecheck on the mutant until one rejects it. A
    // rejection or a stop leaves states for every setup, so no test runs.
    fn typecheck_mutant(
        &self,
        mutant: &Mutant,
        job: &MutantJob<'_>,
        execution: &mut MutantExecution,
    ) {
        let MutantJob {
            evidence, stopped, ..
        } = *job;
        for (index, setup) in self.config.setups.iter().enumerate() {
            if !setup.typecheck_mutants {
                continue;
            }
            if stopped.load(Ordering::Relaxed) || cancellation_signal() != 0 {
                execution.states = vec![TestState::NotRun; self.config.setups.len()];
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
            execution.jobs += 1;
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
                execution.can_continue &= checked.can_continue_mutation();
                execution.states = vec![TestState::NotRun; self.config.setups.len()];
                execution.states[index] = checked.state;
            }
            execution.setups[index].typecheck = Some(checked);
            if rejected {
                break;
            }
        }
    }

    // Runs each setup's selected tests on the mutant, until the run stops.
    fn test_mutant(
        &self,
        mutant: &Mutant,
        job: &MutantJob<'_>,
        selections: &[selection::Selection],
        execution: &mut MutantExecution,
    ) {
        let MutantJob {
            evidence,
            mutant_timeouts,
            stopped,
            ..
        } = *job;
        for (index, setup) in self.config.setups.iter().enumerate() {
            let args = match &selections[index] {
                selection::Selection::Files { command, .. } => command,
                selection::Selection::Full(_) => &setup.test,
                // This setup's tests executed nothing in the source, so the mutant cannot
                // change their result. Other setups' coverage does not alter that.
                selection::Selection::NoCoverage => {
                    execution.setups[index].tests = MutantTests::NoCoverage;
                    execution.states.push(TestState::Passed);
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
            let jobs_before = execution.jobs;
            // A deadline can count only if the job ran to the derived limit,
            // not when a lower timeoutMs cut it short.
            let at_mutant_limit = mutant_timeouts[index] <= setup.timeout_ms;
            let limit = Duration::from_millis(mutant_timeouts[index].min(setup.timeout_ms));
            let kind = match &selections[index] {
                selection::Selection::Files { .. } => JobKind::SelectedMutant(limit, stopped),
                _ => JobKind::Mutant(limit, stopped),
            };
            let mut observed = self
                .run_job(setup, args, evidence, &id, kind)
                .unwrap_or_else(CommandEvidence::error);
            execution.jobs += observed.attempts();
            if let selection::Selection::Files { files, .. } = &selections[index]
                && observed.state != TestState::ExecutionError
                && observed.job_timed_out() == Some(false)
                && observed.can_continue_mutation()
                && !self.test_selection[index].as_ref().unwrap().verifies(
                    &self.directory.0,
                    &observed,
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
                execution.jobs += observed.attempts();
            }
            // Only an unconfirmed attempt, kept above, shows the tests it ran.
            observed.test_evidence = None;
            execution.states.push(
                observed.assessment_state(self.config.count_timeouts_as_killed, at_mutant_limit),
            );
            execution.can_continue &= observed.can_continue_mutation();
            let cleanup_failed = observed.cleanup_failed();
            execution.setups[index].tests = MutantTests::Ran {
                evidence: Box::new(observed),
                selection,
                jobs: execution.jobs - jobs_before,
            };
            if cleanup_failed {
                // Preserve pending setup rows and prevent other workers starting more jobs.
                stopped.store(true, Ordering::Relaxed);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;
