// The mutation engine: plan, prepare, schedule and summarise mutants.
mod mutant;

use super::diagnostics::UnresolvedBreakdown;
use super::jobs::JobKind;
use super::mutation_report::{
    Equivalence, Mutant, MutantKind, MutantOutcome, MutantSetup, MutationReport, OperatorSummary,
    WorkerCheck, WorkerPhase, operator_counts,
};
use super::{Progress, SourceAttribution};
use crate::analysis::Analysis;
use crate::assessment::{self, PseudoTest, TestState};
use crate::execution::{
    CommandEvidence, cancellation_signal,
    project::{CapturedProject, OwnedDirectory, stable_path},
};
use mutant::MutantJob;
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct MutationProgress {
    started: usize,
    completed: usize,
    last_output: Option<Instant>,
    timed_out: usize,
    counted_timeouts: usize,
    execution_errors: usize,
    cancelled: usize,
    not_run: usize,
}

impl MutationProgress {
    fn update(
        &mut self,
        progress: &Progress,
        total: usize,
        finished: bool,
        states: &[TestState],
        setup_count: usize,
        label: &str,
    ) {
        if finished {
            self.completed += 1;
            let missing_setup = states.len() < setup_count || states.contains(&TestState::NotRun);
            if states.contains(&TestState::ExecutionError) {
                self.execution_errors += 1;
            } else if states.contains(&TestState::Cancelled) {
                self.cancelled += 1;
            } else if states.contains(&TestState::CompileError) {
                // Resolved: later setups are skipped, not missing.
            } else if states.contains(&TestState::TimedOut)
                || states.contains(&TestState::CountedTimeout) && missing_setup
            {
                self.timed_out += 1;
            } else if missing_setup {
                self.not_run += 1;
            } else if states.contains(&TestState::CountedTimeout) {
                self.counted_timeouts += 1;
            }
        } else {
            self.started += 1;
        }
        // Event-driven and capped at four updates/second; no polling thread or test changes.
        if self
            .last_output
            .is_none_or(|last| last.elapsed() >= Duration::from_millis(250))
            || self.completed == total
        {
            progress.phase(format_args!(
                "{label}: completed {}/{total}, running {}, remaining {}, unresolved timed-out {}, execution-error {}, cancelled {}, not-run {}",
                self.completed,
                self.started - self.completed,
                total - self.started,
                self.timed_out,
                self.execution_errors,
                self.cancelled,
                self.not_run
            ));
            if self.counted_timeouts > 0 {
                progress.phase(format_args!(
                    "{label}: {} timeouts counted as killed",
                    self.counted_timeouts
                ));
            }
            self.last_output = Some(Instant::now());
        }
    }
}

// Prepared once, before the extreme phase, so both phases reuse the copies and
// their baselines instead of copying the project and checking it again.
pub(super) struct Workers {
    copies: Vec<(CapturedProject, OwnedDirectory)>,
    pub(super) baselines: Vec<WorkerCheck>,
    pub(super) ready: bool,
    error: Option<String>,
    preparation_ms: f64,
}

pub(super) struct MutationContext<'a> {
    pub(super) facts: &'a [Result<Analysis, String>],
    pub(super) baselines: &'a [TestState],
    pub(super) evidence: &'a Path,
    pub(super) progress: &'a Progress,
    pub(super) mutant_timeouts: &'a [u64],
}

struct MutationPlan {
    mutants: Vec<Mutant>,
    switching: bool,
    operators: bool,
}

impl MutationPlan {
    fn label(&self) -> &'static str {
        if self.operators {
            "mutation"
        } else {
            "extreme"
        }
    }
}

struct MutationPreparation {
    worker_baselines: Vec<WorkerCheck>,
    prepared_baselines: Vec<WorkerCheck>,
    prepared_baseline_ms: Option<f64>,
    switch_preparation_ms: Option<f64>,
    preparation_ms: f64,
    worker_ready: bool,
    worker_limit: usize,
}

struct MutationSchedule {
    executions: Vec<Vec<TestState>>,
    jobs_attempted: usize,
    workers_used: usize,
    scheduling_ms: f64,
    stopped: bool,
    run_error: Option<String>,
}

pub(super) enum MutationKind<'a> {
    Operators { switching: bool },
    Extreme { sources: &'a [SourceAttribution] },
}

impl CapturedProject {
    pub(super) fn prepare_workers(&self, limit: usize, progress: &Progress) -> Workers {
        progress.phase(format_args!(
            "worker preparation: {limit} worker(s), {} requested",
            self.config.workers
        ));
        let started = Instant::now();
        let mut workers = Workers {
            copies: Vec::new(),
            baselines: Vec::new(),
            ready: true,
            error: None,
            preparation_ms: 0.0,
        };
        for worker_id in 1..limit {
            progress.phase(format_args!("preparing worker {worker_id}"));
            let prepared = (|| {
                self.unchanged()?;
                let worker = self.copy_worker()?;
                let receipts = worker.prepare_evidence()?;
                Ok::<_, String>((worker, receipts))
            })();
            let (worker, receipts) = match prepared {
                Ok(prepared) => prepared,
                Err(error) => {
                    workers.error = Some(error);
                    workers.ready = false;
                    break;
                }
            };
            for (index, setup) in worker.config.setups.iter().enumerate() {
                if cancellation_signal() != 0 {
                    workers.ready = false;
                    break;
                }
                let id = format!(
                    "{}-worker-{worker_id}-baseline-{index}",
                    receipts.0.file_name().unwrap().to_str().unwrap()
                );
                progress.phase(format_args!("worker {worker_id} baseline {:?}", setup.name));
                // A mutant typecheck failure counts as the mutant's only if this
                // copy's unchanged source passes the same command.
                let typecheck = setup
                    .typecheck
                    .as_ref()
                    .filter(|_| setup.typecheck_mutants)
                    .map(|args| (args, JobKind::Typecheck, WorkerPhase::Typecheck));
                for (args, kind, phase) in typecheck.into_iter().chain([(
                    &setup.test,
                    JobKind::Test,
                    WorkerPhase::Baseline,
                )]) {
                    let job_id = match phase {
                        WorkerPhase::Typecheck => format!("{id}-typecheck"),
                        _ => id.clone(),
                    };
                    let checked = worker
                        .run_job(setup, args, &receipts.0, &job_id, kind)
                        .unwrap_or_else(CommandEvidence::error);
                    workers.ready &= checked.state == TestState::Passed;
                    workers.baselines.push(WorkerCheck {
                        setup: setup.name.clone(),
                        worker: Some(worker_id),
                        phase,
                        evidence: checked,
                    });
                    if !workers.ready {
                        break;
                    }
                }
                if !workers.ready {
                    break;
                }
            }
            workers.copies.push((worker, receipts));
            if !workers.ready {
                break;
            }
        }
        workers.preparation_ms = started.elapsed().as_secs_f64() * 1000.0;
        workers
    }

    fn plan_mutation(
        &self,
        facts: &[Result<Analysis, String>],
        kind: MutationKind<'_>,
    ) -> MutationPlan {
        let (switching, extreme_sources) = match kind {
            MutationKind::Operators { switching } => (switching, None),
            MutationKind::Extreme { sources } => (false, Some(sources)),
        };
        let mut mutants = Vec::new();
        let mut plan = |source_index: usize,
                        local_id: usize,
                        offset: usize,
                        original: &str,
                        replacement: &'static str,
                        kind: MutantKind| {
            mutants.push(Mutant {
                id: mutants.len(),
                source_index,
                local_id,
                path: stable_path(&self.sources[source_index].0),
                offset,
                original: original.into(),
                replacement,
                kind,
                setups: self
                    .config
                    .setups
                    .iter()
                    .map(|setup| MutantSetup::not_run(&setup.name))
                    .collect(),
                execution_ms: None,
                preparation_error: None,
                restoration_error: None,
            });
        };
        for (source_index, fact) in facts.iter().enumerate() {
            if let Ok(analysis) = fact {
                if let Some(sources) = extreme_sources {
                    let functions = &sources[source_index].result.as_ref().unwrap().functions;
                    for (index, scope) in analysis.scopes.iter().enumerate() {
                        let function = &functions[index];
                        if matches!(function.pseudo_test, Some(PseudoTest::NotApplicable(_))) {
                            continue;
                        }
                        let body = scope.body.start as usize..scope.body.end as usize;
                        plan(
                            source_index,
                            index,
                            body.start,
                            &self.sources[source_index].1[body],
                            analysis.extreme_body(scope),
                            MutantKind::Extreme {
                                name: scope.name.clone(),
                                start: scope.span.start,
                                coverage: function.coverage,
                            },
                        );
                    }
                    continue;
                }
                for operator in &analysis.operators {
                    for (alternative, replacement) in operator.replacements.iter().enumerate() {
                        let local_id = operator.first_id + alternative;
                        let equivalence = analysis
                            .equivalences
                            .iter()
                            .find(|declaration| declaration.local_id == Some(local_id))
                            .map(|declaration| Equivalence {
                                start: declaration.start,
                                end: declaration.end,
                                reason: declaration.reason.clone(),
                            });
                        plan(
                            source_index,
                            local_id,
                            operator.offset,
                            operator.original,
                            replacement,
                            MutantKind::Operator {
                                operator: operator.kind,
                                equivalence,
                            },
                        );
                    }
                }
            }
        }
        MutationPlan {
            mutants,
            switching,
            operators: extreme_sources.is_none(),
        }
    }

    // Returns the preparation and its first error, which the schedule takes over.
    fn prepare_mutation(
        &mut self,
        context: &MutationContext<'_>,
        plan: &MutationPlan,
        ready: bool,
        workers: &mut Workers,
    ) -> (MutationPreparation, Option<String>) {
        let MutationContext {
            facts,
            evidence,
            progress,
            ..
        } = *context;
        let MutationPlan {
            mutants: plan,
            switching,
            operators,
        } = plan;
        let (switching, operators) = (*switching, *operators);
        // The operator phase reports the shared workers once, in the stable
        // mutation section, and closes them after the last phase.
        let mut run_error = if operators {
            workers.error.take()
        } else {
            None
        };
        // Only a switching run that can start mutants prepares sources.
        let switch = switching && ready && !plan.is_empty();
        let switch_preparation_started = switch.then(Instant::now);
        let prepared_sources = if switch {
            let mut offset = 0;
            let prepared = facts
                .iter()
                .enumerate()
                .map(|(source_index, fact)| {
                    let analysis = fact.as_ref().map_err(Clone::clone)?;
                    let source = &self.sources[source_index].1;
                    let transformed = analysis.switched_with_offset(source, offset)?;
                    offset += analysis.count();
                    Ok::<_, String>(transformed)
                })
                .collect::<Result<Vec<_>, _>>();
            match prepared {
                Ok(sources) => Some(sources),
                Err(error) => {
                    run_error.get_or_insert(error);
                    None
                }
            }
        } else {
            None
        };
        let worker_limit = self.config.workers.min(plan.len());
        let preparation_started = Instant::now();
        let mut worker_baselines = if operators {
            std::mem::take(&mut workers.baselines)
        } else {
            Vec::new()
        };
        let mut prepared_baselines = Vec::new();
        let mut prepared_baseline_ms = None;
        // A switching run cannot start mutants without its prepared sources.
        let mut worker_ready = ready && (!switch || prepared_sources.is_some());
        if let Some(sources) = &prepared_sources {
            for (worker_id, (worker, receipts)) in (1..worker_limit).zip(&mut workers.copies) {
                if let Err(error) = worker.install_prepared_sources(sources) {
                    run_error.get_or_insert(error);
                    worker_ready = false;
                    break;
                }
                let (rows, ready) = worker.run_prepared_baselines(
                    &receipts.0,
                    &format!("worker-{worker_id}-prepared"),
                    Some(worker_id),
                    progress,
                );
                worker_ready &= ready;
                worker_baselines.extend(rows);
                if !worker_ready {
                    break;
                }
            }
            if worker_ready {
                if let Err(error) = self.install_prepared_sources(sources) {
                    run_error.get_or_insert(error);
                    worker_ready = false;
                } else {
                    let prepared_baseline_started = Instant::now();
                    let (rows, ready) =
                        self.run_prepared_baselines(evidence, "primary", None, progress);
                    worker_ready &= ready;
                    prepared_baselines = rows;
                    prepared_baseline_ms =
                        Some(prepared_baseline_started.elapsed().as_secs_f64() * 1000.0);
                }
            }
        }
        let switch_preparation_ms =
            switch_preparation_started.map(|started| started.elapsed().as_secs_f64() * 1000.0);
        let mut preparation_ms = preparation_started.elapsed().as_secs_f64() * 1000.0;
        if operators {
            preparation_ms += workers.preparation_ms;
        }
        let preparation = MutationPreparation {
            worker_baselines,
            prepared_baselines,
            prepared_baseline_ms,
            switch_preparation_ms,
            preparation_ms,
            worker_ready,
            worker_limit,
        };
        (preparation, run_error)
    }

    fn schedule_mutation(
        &mut self,
        context: &MutationContext<'_>,
        plan: &mut MutationPlan,
        preparation: &MutationPreparation,
        mut run_error: Option<String>,
        workers: &mut Workers,
    ) -> MutationSchedule {
        let MutationContext {
            facts,
            evidence,
            progress,
            mutant_timeouts,
            ..
        } = *context;
        let label = plan.label();
        let switching = plan.switching;
        let mutants = &plan.mutants;
        let mut executions = vec![Vec::new(); mutants.len()];
        let mut jobs_attempted = 0;
        let worker_ready = preparation.worker_ready;
        let worker_limit = preparation.worker_limit;
        let next = AtomicUsize::new(0);
        let stopped = AtomicBool::new(!worker_ready);
        let setup_count = self.config.setups.len();
        let workers_used = if worker_ready && cancellation_signal() == 0 {
            worker_limit
        } else {
            0
        };
        let scheduling_started = Instant::now();
        progress.phase(format_args!(
            "{label}: {} worker(s) used, {} planned",
            workers_used,
            mutants.len()
        ));
        let live = Mutex::new(MutationProgress::default());
        if workers_used > 0 {
            let run_worker = |project: &mut CapturedProject, receipts: &Path| {
                let mut finished = Vec::new();
                while !stopped.load(Ordering::Relaxed) && cancellation_signal() == 0 {
                    let id = next.fetch_add(1, Ordering::Relaxed);
                    let Some(mutant) = mutants.get(id) else {
                        break;
                    };
                    if stopped.load(Ordering::Relaxed) || cancellation_signal() != 0 {
                        break;
                    }
                    if progress.enabled {
                        live.lock().unwrap_or_else(|e| e.into_inner()).update(
                            progress,
                            mutants.len(),
                            false,
                            &[],
                            setup_count,
                            label,
                        );
                    }
                    let result = project.run_mutant(
                        facts[mutant.source_index].as_ref().unwrap(),
                        mutant,
                        &MutantJob {
                            evidence: receipts,
                            switching,
                            mutant_timeouts,
                            stopped: &stopped,
                        },
                    );
                    if progress.enabled {
                        live.lock().unwrap_or_else(|e| e.into_inner()).update(
                            progress,
                            mutants.len(),
                            true,
                            &result.states,
                            setup_count,
                            label,
                        );
                    }
                    if result.restoration_error.is_some() || !result.can_continue {
                        stopped.store(true, Ordering::Relaxed);
                    }
                    finished.push((id, result));
                }
                finished
            };
            let finished = thread::scope(|scope| {
                let mut handles = Vec::new();
                for (worker, receipts) in workers.copies.iter_mut().take(workers_used - 1) {
                    let run_worker = &run_worker;
                    match thread::Builder::new()
                        .spawn_scoped(scope, move || run_worker(worker, &receipts.0))
                    {
                        Ok(handle) => handles.push(handle),
                        Err(error) => {
                            stopped.store(true, Ordering::Relaxed);
                            run_error.get_or_insert(format!("start worker: {error}"));
                            break;
                        }
                    }
                }
                let mut finished = run_worker(self, evidence);
                for handle in handles {
                    match handle.join() {
                        Ok(results) => finished.extend(results),
                        Err(_) => {
                            run_error.get_or_insert("mutation worker panicked".into());
                        }
                    }
                }
                finished
            });
            for (id, mut result) in finished {
                executions[id] = std::mem::take(&mut result.states);
                jobs_attempted += result.jobs;
                if let Some(error) = &result.restoration_error {
                    run_error.get_or_insert_with(|| error.clone());
                }
                plan.mutants[id].record(result);
            }
        }
        let scheduling_ms = scheduling_started.elapsed().as_secs_f64() * 1000.0;
        MutationSchedule {
            executions,
            jobs_attempted,
            workers_used,
            scheduling_ms,
            stopped: stopped.load(Ordering::Relaxed),
            run_error,
        }
    }

    fn summarize_mutation(
        &self,
        context: &MutationContext<'_>,
        plan: MutationPlan,
        preparation: MutationPreparation,
        schedule: MutationSchedule,
        cleanup_ms: f64,
        started: Instant,
    ) -> (MutationReport, bool) {
        let MutationContext {
            facts,
            baselines,
            progress,
            ..
        } = *context;
        let label = plan.label();
        let MutationPlan {
            mutants,
            switching,
            operators,
        } = plan;
        let MutationPreparation {
            worker_baselines,
            prepared_baselines,
            prepared_baseline_ms,
            switch_preparation_ms,
            preparation_ms,
            worker_ready,
            ..
        } = preparation;
        let MutationSchedule {
            executions,
            jobs_attempted,
            workers_used,
            scheduling_ms,
            stopped,
            run_error,
        } = schedule;
        let planned = mutants.len();
        let declared: Vec<_> = mutants.iter().map(Mutant::declared).collect();
        let assessed = assessment::mutation(baselines, planned, &executions, &declared);
        let outcomes: Vec<_> = mutants
            .into_iter()
            .zip(assessed.outcomes)
            .map(|(mutant, verdict)| MutantOutcome { mutant, verdict })
            .collect();
        let operators = operators.then(|| OperatorSummary {
            enabled: self.config.mutation_operators.clone(),
            counts: operator_counts(facts, &outcomes),
        });
        let can_continue =
            worker_ready && !stopped && run_error.is_none() && cancellation_signal() == 0;
        let report = MutationReport {
            switching,
            complete: worker_ready
                && assessed.complete
                && run_error.is_none()
                && cancellation_signal() == 0,
            killed: assessed.killed,
            survived: assessed.survived,
            counted_timeouts: assessed.counted_timeouts,
            equivalent: assessed.equivalent,
            compile_errors: assessed.compile_errors,
            score: assessed.score,
            outcomes,
            jobs_attempted,
            execution_ms: started.elapsed().as_secs_f64() * 1000.0,
            workers_requested: self.config.workers,
            workers_used,
            worker_baselines,
            worker_preparation_ms: preparation_ms,
            mutation_wall_ms: scheduling_ms,
            worker_cleanup_ms: cleanup_ms,
            error: run_error,
            prepared_baselines,
            switch_preparation_ms,
            prepared_baseline_ms,
            operators,
        };
        let completed = report.completed();
        let unresolved = report.unresolved();
        let breakdown = UnresolvedBreakdown::of(&report.outcomes);
        progress.phase(format_args!(
            "{label} finished: completed {}/{}, running 0, not run {}, resolved {}, unresolved {} (timed-out {}, execution-error {}, cancelled {}, not-run {}, unassessed {})",
            completed,
            planned,
            report.not_run(),
            planned - unresolved,
            unresolved,
            breakdown.timed_out - assessed.counted_timeouts,
            breakdown.execution_errors,
            breakdown.cancelled,
            breakdown.not_run,
            breakdown.unassessed
        ));
        if assessed.counted_timeouts > 0 {
            progress.phase(format_args!(
                "{label}: {} timeouts counted as killed",
                assessed.counted_timeouts
            ));
        }
        (report, can_continue)
    }

    pub(super) fn mutate(
        &mut self,
        context: &MutationContext<'_>,
        ready: bool,
        kind: MutationKind<'_>,
        workers: &mut Workers,
    ) -> (MutationReport, bool) {
        let started = Instant::now();
        let mut plan = self.plan_mutation(context.facts, kind);
        let (preparation, run_error) = self.prepare_mutation(context, &plan, ready, workers);
        let mut schedule =
            self.schedule_mutation(context, &mut plan, &preparation, run_error, workers);
        // The operator phase is the last to use the shared workers.
        let cleanup_started = Instant::now();
        if plan.operators {
            for (worker, receipts) in workers.copies.drain(..) {
                for directory in [receipts, worker.directory] {
                    if let Err(error) = directory.close() {
                        schedule.run_error.get_or_insert(error);
                    }
                }
            }
        }
        let cleanup_ms = cleanup_started.elapsed().as_secs_f64() * 1000.0;
        self.summarize_mutation(context, plan, preparation, schedule, cleanup_ms, started)
    }
}

#[cfg(test)]
mod tests;
