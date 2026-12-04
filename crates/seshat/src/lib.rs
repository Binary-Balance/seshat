// Both command entry points share private modules; only entry functions are public.
mod analysis;
mod assessment;
mod cli;
mod coverage;
mod execution;
pub use cli::main as cli_main;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    process::ExitCode,
};

/// A proof command's result. An assessment stays typed until the
/// cancellation signal is read, so the signal is read once for both
/// its scores and the report's `cancelled`.
enum Proof {
    Report(Value),
    Assessment {
        assessment: Box<execution::Assessment>,
        collect: bool,
    },
}

fn run(args: &[String]) -> Result<Proof, String> {
    let mode = args
        .first()
        .ok_or("expected inspect, score, prepare, replace, execute, capture, collect or check")?;
    if matches!(mode.as_str(), "capture" | "collect" | "check") {
        if args.len() != 3 {
            return Err(format!(
                "expected {mode} <seshat.json> <existing scratch directory>"
            ));
        }
        execution::install_cancellation()?;
        let project = execution::CapturedProject::capture(
            std::path::Path::new(&args[1]),
            std::path::Path::new(&args[2]),
            match mode.as_str() {
                "check" => Some(execution::AssessmentMode::Check),
                "collect" => Some(execution::AssessmentMode::Crap),
                _ => None,
            },
        )?;
        return if mode == "capture" {
            project.inspect().map(Proof::Report)
        } else {
            let mode = if mode == "check" {
                execution::AssessmentMode::Check
            } else {
                execution::AssessmentMode::Crap
            };
            Ok(Proof::Assessment {
                assessment: Box::new(project.assess_with_strategy(mode, false, false)?),
                collect: mode == execution::AssessmentMode::Crap,
            })
        };
    }
    if mode == "execute" {
        if args.len() != 3 {
            return Err("expected execute <manifest> <replace|switch>".into());
        }
        execution::install_cancellation()?;
        let config = serde_json::from_str(
            &fs::read_to_string(args.get(1).ok_or("manifest missing")?)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        return execution::Session::capture(config)?
            .execute(args.get(2).ok_or("strategy missing")?)
            .map(Proof::Report);
    }
    let path = args.get(1).ok_or("source missing")?;
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let analysis = analysis::Analysis::inspect(path, &source)?;
    let value = match mode.as_str() {
        "inspect" => analysis.json(),
        "score" => {
            let reports: Vec<Value> = args[2..]
                .iter()
                .map(|p| {
                    fs::read_to_string(p)
                        .map_err(|e| e.to_string())
                        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
                })
                .collect::<Result<_, _>>()?;
            coverage::attribute(&analysis, path, &source, &reports).json()
        }
        "prepare" => {
            fs::write(
                args.get(2).ok_or("target missing")?,
                analysis.switched(&source)?,
            )
            .map_err(|e| e.to_string())?;
            json!({"mutants":analysis.count()})
        }
        "replace" => {
            let id = args
                .get(3)
                .ok_or("mutant ID missing")?
                .parse::<usize>()
                .map_err(|e| e.to_string())?;
            fs::write(
                args.get(2).ok_or("target missing")?,
                analysis.replace(&source, id)?,
            )
            .map_err(|e| e.to_string())?;
            json!({"mutant":id})
        }
        _ => return Err("unknown proof command".into()),
    };
    Ok(Proof::Report(value))
}

// `collect` assesses without mutation, under its own phase name.
fn collected(mut assessment: execution::Assessment, collect: bool, signal: usize) -> Value {
    if signal != 0 {
        assessment.cancel();
    }
    let mut value = assessment.json();
    if collect {
        value["phase"] = json!("collect");
    }
    value
}

fn finish(mut value: Value, signal: usize) -> (Value, u8) {
    if signal != 0 {
        value["complete"] = json!(false);
        value["cancelled"] = json!(true);
        value["signal"] = json!(signal);
        if let Some(score) = value.get_mut("score") {
            *score = Value::Null;
        }
    }
    let status = exit_status(signal, value["complete"] != false);
    (value, status)
}

fn exit_status(signal: usize, complete: bool) -> u8 {
    if signal != 0 {
        #[cfg(unix)]
        {
            128 + signal as u8
        }
        #[cfg(windows)]
        {
            // Windows console control events do not have POSIX signal exit codes.
            2
        }
    } else if complete {
        0
    } else {
        2
    }
}

pub fn proof_main() -> ExitCode {
    let proof = env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "arguments must be UTF-8".to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .and_then(|args| run(&args));
    let signal = execution::cancellation_signal();
    let value = match proof {
        Ok(Proof::Report(value)) => value,
        Ok(Proof::Assessment {
            assessment,
            collect,
        }) => collected(*assessment, collect, signal),
        Err(error) => json!({"complete":false,"error":error}),
    };
    let (value, status) = finish(value, signal);
    write_output(&format!("{value}\n"), status)
}

fn write_output(output: &str, status: u8) -> ExitCode {
    match io::stdout().lock().write_all(output.as_bytes()) {
        Ok(()) => status.into(),
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "seshat: write report: {error}");
            2.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use execution::{Assessment, AssessmentMode, MutationReport, PseudoTestingReport};

    fn complete_check() -> Assessment {
        Assessment::example(AssessmentMode::Check, Vec::new(), Vec::new()).with_phases(
            PseudoTestingReport::example(MutationReport::example(Vec::new(), true, None)),
            MutationReport::example(Vec::new(), true, Some(100.0)),
        )
    }

    #[test]
    fn one_signal_decides_cancellation_and_withheld_scores() {
        let (value, status) = finish(collected(complete_check(), false, 2), 2);
        // Windows console control events exit 2 instead.
        assert_eq!(status, if cfg!(unix) { 130 } else { 2 });
        assert_eq!(value["cancelled"], true);
        assert_eq!(value["signal"], 2);
        assert_eq!(value["complete"], false);
        assert_eq!(value["mutation"]["complete"], false);
        assert!(value["mutation"]["score"].is_null());
        assert_eq!(value["pseudoTesting"]["complete"], false);
        let (value, status) = finish(collected(complete_check(), false, 0), 0);
        assert_eq!(status, 0);
        assert!(value.get("cancelled").is_none());
        assert_eq!(value["mutation"]["score"], 100.0);
        assert_eq!(value["phase"], "check");
        let (value, _) = finish(collected(complete_check(), true, 0), 0);
        assert_eq!(value["phase"], "collect");
    }
}
