use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs, io,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const BINARY: &str = env!("CARGO_BIN_EXE_seshat-proofs");
static NEXT: AtomicUsize = AtomicUsize::new(0);
// macOS creates pipes before setting close-on-exec, so concurrent children can inherit the reader.
static CHILD_PROCESS_LOCK: Mutex<()> = Mutex::new(());

struct Fixture {
    root: PathBuf,
    config: Value,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "seshat-proof-input-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        // Node resolves source paths through aliases such as macOS's /var -> /private/var.
        #[cfg(unix)]
        let root = root.canonicalize().unwrap();
        fs::create_dir(root.join("input")).unwrap();
        fs::create_dir(root.join("scratch")).unwrap();
        fs::write(
            root.join("input/subject.ts"),
            "export const ready = 1 === 1;\n",
        )
        .unwrap();
        let config = json!({
            "template":root.join("input"), "scratch":root.join("scratch"),
            "source":"subject.ts", "runner":"observed", "limit":1,
            "test":node("require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({complete:true,passed:1,failed:0,errors:0,timeouts:0}))")
        });
        Self { root, config }
    }

    fn execute(&self, strategy: &str) -> Command {
        let path = self.root.join("config.json");
        fs::write(&path, self.config.to_string()).unwrap();
        let mut command = Command::new(BINARY);
        command.args(["execute"]).arg(path).arg(strategy);
        command
    }

    fn clean(&self) {
        assert_eq!(fs::read_dir(self.root.join("scratch")).unwrap().count(), 0);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn node(script: &str) -> Value {
    json!(["node", "-e", script])
}

fn report(output: &Output, status: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(status),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn command_root_loads_captured_scripts() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    for strategy in ["replace", "switch"] {
        let mut fixture = Fixture::new();
        fs::write(
            fixture.root.join("input/check.cjs"),
            "require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({complete:true,passed:1,failed:0,errors:0,timeouts:0}));",
        )
        .unwrap();
        for phase in ["typecheck", "build", "test"] {
            fixture.config[phase] = json!(["node", "@ROOT@/check.cjs"]);
        }
        let value = report(&fixture.execute(strategy).output().unwrap(), 0);
        assert_eq!(value["complete"], true, "{value}");
        fixture.clean();
    }
}

#[test]
fn failed_original_and_prepared_checks_never_start_mutants() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    for strategy in ["replace", "switch"] {
        for (phase, failing_command, failing_call, expected_trace) in [
            ("original-typecheck", "typecheck", 1, vec!["typecheck"]),
            ("original-build", "build", 1, vec!["typecheck", "build"]),
            (
                "original-baseline",
                "test",
                1,
                vec!["typecheck", "build", "test"],
            ),
            (
                "prepared-build",
                "build",
                2,
                vec!["typecheck", "build", "test", "build"],
            ),
            (
                "prepared-baseline",
                "test",
                2,
                vec!["typecheck", "build", "test", "build", "test"],
            ),
        ] {
            if strategy == "replace" && phase.starts_with("prepared-") {
                continue;
            }
            let mut fixture = Fixture::new();
            let trace = fixture.root.join("trace.json");
            for command in ["typecheck", "build", "test"] {
                let script = format!(
                    "const fs=require('fs'), path={path}, name={name};
                    const trace=fs.existsSync(path)?JSON.parse(fs.readFileSync(path,'utf8')):[];
                    trace.push({{command:name,mutant:process.env.SESHAT_MUTANT_ID}});
                    fs.writeFileSync(path,JSON.stringify(trace));
                    const fail=name==={failing}&&trace.filter(row=>row.command===name).length==={call};
                    if(name==='test')fs.writeFileSync(process.env.SESHAT_RECEIPT,
                      JSON.stringify({{complete:true,passed:fail?0:1,failed:fail?1:0,errors:0,timeouts:0}}));
                    process.exit(fail?1:0);",
                    path = json!(trace),
                    name = json!(command),
                    failing = json!(failing_command),
                    call = failing_call,
                );
                fixture.config[command] = node(&script);
            }
            let value = report(&fixture.execute(strategy).output().unwrap(), 2);
            assert_eq!(value["complete"], false, "{phase}: {value}");
            assert_eq!(value["phase"], phase);
            assert_eq!(value["evidence"]["exit"], 1);
            assert_eq!(
                value["evidence"]["state"],
                if failing_command == "test" {
                    "failed"
                } else {
                    "execution-error"
                }
            );
            assert!(value["score"].is_null());
            assert!(value["outcomes"].is_null());
            let trace: Vec<Value> = serde_json::from_slice(&fs::read(trace).unwrap()).unwrap();
            let commands: Vec<_> = trace
                .iter()
                .map(|row| row["command"].as_str().unwrap())
                .collect();
            assert_eq!(commands, expected_trace, "{strategy}: {phase}");
            assert!(trace.iter().all(|row| row["mutant"] == "-1"));
            fixture.clean();
        }
    }
}

#[test]
fn truncated_test_output_keeps_kills_and_schedules_later_mutants() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    for strategy in ["replace", "switch"] {
        let mut fixture = Fixture::new();
        fixture.config["runner"] = json!("node");
        fixture.config["limit"] = json!(2);
        fs::write(
            fixture.root.join("input/subject.ts"),
            "export function adult(age: number) { return age >= 18; }\n",
        )
        .unwrap();
        fs::write(
            fixture.root.join("input/reporter.mjs"),
            include_str!("../adapters/node-reporter.mjs"),
        )
        .unwrap();
        fs::write(
            fixture.root.join("input/check.mjs"),
            "import {test} from 'node:test'; import assert from 'node:assert/strict';
            import {adult} from './subject.ts';
            test('boundaries', () => {
                if (Number(process.env.SESHAT_MUTANT_ID) >= 0) console.log('x'.repeat(5*1024*1024));
                assert.equal(adult(18), true); assert.equal(adult(17), false);
            });",
        )
        .unwrap();
        fixture.config["test"] = json!([
            "node",
            "--test",
            "--test-reporter=./reporter.mjs",
            "check.mjs"
        ]);
        let result = report(&fixture.execute(strategy).output().unwrap(), 0);
        assert_eq!(result["complete"], true, "{strategy}: {result}");
        assert_eq!(result["score"].as_f64(), Some(100.0));
        let outcomes = result["outcomes"].as_array().unwrap();
        assert_eq!(outcomes.len(), 2);
        for outcome in outcomes {
            assert_eq!(outcome["verdict"], "killed");
            let evidence = &outcome["evidence"];
            assert_eq!(evidence["outputTruncated"], true);
            assert_eq!(evidence["timedOut"], false);
            assert_eq!(evidence["report"]["complete"], true);
            assert!(evidence["diagnostic"].as_str().unwrap().chars().count() <= 2000);
        }
        fixture.clean();
    }
}

#[test]
fn invalid_configuration_never_starts_an_earlier_command() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    let mut fixture = Fixture::new();
    let marker = fixture.root.join("started");
    fixture.config["typecheck"] = node(&format!(
        "require('fs').writeFileSync({}, 'started')",
        json!(marker)
    ));
    let original = fixture.config.clone();
    for (key, value) in [
        ("runner", Value::Null),
        ("runner", json!("unknown")),
        ("runner", json!(3)),
        ("test", Value::Null),
        ("test", json!([])),
        ("test", json!(["node", 3])),
        ("test", json!([" "])),
        ("test", json!(["node", "bad\0arg"])),
        ("build", json!(false)),
        ("typecheck", json!([])),
        ("timeoutMs", json!(0)),
        ("timeoutMs", json!("100")),
        ("limit", json!(-1)),
        ("scenario", json!(false)),
        ("scenario", json!("bad\0scenario")),
    ] {
        fixture.config = original.clone();
        fixture.config[key] = value;
        let output = fixture.execute("replace").output().unwrap();
        let value = report(&output, 2);
        assert_eq!(value["complete"], false, "{key}: {value}");
        assert!(value["error"].is_string(), "{key}: {value}");
        assert!(!marker.exists(), "{key}: validation ran a command");
        fixture.clean();
    }
    fixture.config = original;
    let output = fixture.execute("unknown").output().unwrap();
    assert_eq!(report(&output, 2)["complete"], false);
    assert!(!marker.exists(), "invalid strategy ran a command");
    fixture.clean();
}

#[test]
fn non_utf8_arguments_return_a_controlled_error() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    #[cfg(unix)]
    let argument = {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![0xff])
    };
    #[cfg(windows)]
    let argument = {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&[0xd800])
    };
    let output = Command::new(BINARY).arg(argument).output().unwrap();
    let value = report(&output, 2);
    assert_eq!(value["complete"], false);
    assert!(value["error"].as_str().unwrap().contains("UTF-8"));
}

#[test]
fn closed_stdout_returns_an_output_error_without_panicking() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    let fixture = Fixture::new();
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let output = Command::new(BINARY)
        .arg("inspect")
        .arg(fixture.root.join("input/subject.ts"))
        .stdout(Stdio::from(writer))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("write report"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn successful_transform_commands_need_no_complete_field() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    let fixture = Fixture::new();
    let source = fixture.root.join("input/subject.ts");
    for mode in ["inspect", "prepare", "replace"] {
        let mut command = Command::new(BINARY);
        command.arg(mode).arg(&source);
        if mode != "inspect" {
            command.arg(fixture.root.join("output.ts"));
        }
        if mode == "replace" {
            command.arg("0");
        }
        let value = report(&command.output().unwrap(), 0);
        assert!(value.get("complete").is_none(), "{mode}: {value}");
    }
}

#[test]
fn invalid_receipts_fail_closed_and_remove_scratch() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    let mut fixture = Fixture::new();
    assert_eq!(
        report(&fixture.execute("replace").output().unwrap(), 0)["complete"],
        true
    );
    fixture.config["test"] = node(
        "require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({complete:true,passed:1,failed:0,errors:0,timeouts:0}) + ' '.repeat(32*1024*1024))",
    );
    let value = report(&fixture.execute("replace").output().unwrap(), 2);
    assert_eq!(value["complete"], false);
    assert_eq!(value["evidence"]["state"], "execution-error");
    assert!(
        value["evidence"]["evidenceError"]
            .as_str()
            .unwrap()
            .contains("32 MiB")
    );
    fixture.clean();
    for (script, expected) in [
        (
            "require('fs').writeFileSync(process.env.SESHAT_RECEIPT, 'not JSON')",
            Some("invalid report JSON"),
        ),
        (
            "require('fs').mkdirSync(process.env.SESHAT_RECEIPT)",
            Some("regular file"),
        ),
        ("", None),
    ] {
        fixture.config["test"] = node(script);
        let value = report(&fixture.execute("replace").output().unwrap(), 2);
        assert_eq!(value["evidence"]["state"], "execution-error");
        let error = value["evidence"]["evidenceError"].as_str().unwrap();
        if let Some(expected) = expected {
            assert!(error.contains(expected), "{error}");
        }
        fixture.clean();
    }
}

#[test]
fn proof_commands_clear_ambient_node_options_and_use_private_scratch() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    let mut fixture = Fixture::new();
    let marker = fixture.root.join("preloaded");
    let preload = fixture.root.join("preload.cjs");
    fs::write(
        &preload,
        format!(
            "require('fs').writeFileSync({}, 'preloaded')",
            json!(marker)
        ),
    )
    .unwrap();
    let script = "const fs=require('fs'); if(process.env.NODE_OPTIONS || process.env.NODE_PATH) throw Error('ambient Node configuration'); if(process.platform!=='win32' && (fs.statSync('.').mode & 0o777)!==0o700) throw Error('scratch permissions'); fs.writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({complete:true,passed:1,failed:0,errors:0,timeouts:0}));";
    for key in ["typecheck", "build", "test"] {
        fixture.config[key] = node(script);
    }
    let output = fixture
        .execute("replace")
        .env("NODE_OPTIONS", format!("--require={}", json!(preload)))
        .env("NODE_PATH", fixture.root.join("ambient-modules"))
        .output()
        .unwrap();
    assert_eq!(report(&output, 0)["complete"], true);
    assert!(!marker.exists(), "ambient preload executed");
    fixture.clean();

    fs::write(
        fixture.root.join("input/package.json"),
        r#"{"type":"module"}"#,
    )
    .unwrap();
    fs::write(
        fixture.root.join("input/subject.ts"),
        "export const ready = 1 === 1; if (!ready) throw new Error('application guard');\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("input/reporter.mjs"),
        include_str!("../adapters/node-reporter.mjs"),
    )
    .unwrap();
    fs::write(fixture.root.join("input/check.mjs"), "import {test} from 'node:test'; import assert from 'node:assert/strict'; import {existsSync} from 'node:fs'; import './subject.ts'; test('own observer',()=>{assert.match(process.env.NODE_OPTIONS, /^--import=/); assert.ok(existsSync(process.env.SESHAT_LOAD_CONTEXT)); assert.equal(process.env.NODE_PATH, undefined);});").unwrap();
    fixture.config["runner"] = json!("node");
    fixture.config["test"] = json!([
        "node",
        "--test",
        "--test-reporter=./reporter.mjs",
        "check.mjs"
    ]);
    let output = fixture
        .execute("replace")
        .env("NODE_OPTIONS", format!("--require={}", json!(preload)))
        .env("NODE_PATH", fixture.root.join("ambient-modules"))
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let numbers = |version: &str| {
        version
            .split('.')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
    };
    let supported: Value =
        serde_json::from_str(include_str!("../adapters/supported-versions.json")).unwrap();
    let (minimum, below) = supported["node"]
        .as_str()
        .and_then(|range| range.strip_prefix(">="))
        .and_then(|range| range.split_once(" <"))
        .unwrap();
    let (minimum, below) = (numbers(minimum).unwrap(), below.parse::<u32>().unwrap());
    let observed = numbers(value["baseline"]["report"]["node"].as_str().unwrap())
        .is_ok_and(|version| version.len() == 3 && version >= minimum && version[0] < below);
    let value = report(&output, if observed { 0 } else { 2 });
    assert_eq!(value["baseline"]["state"], "passed");
    assert_eq!(
        value["outcomes"][0]["evidence"]["report"]["moduleFailures"]
            .as_array()
            .unwrap()
            .len(),
        usize::from(observed)
    );
    assert!(
        !marker.exists(),
        "ambient preload executed alongside the observer"
    );
    fixture.clean();
}

// Ignored SIGCHLD survives this exec path with auto-reaping on Linux. macOS
// does not reproduce that failure; shared ownership controls still run on Unix.
#[cfg(target_os = "linux")]
#[test]
fn wait_and_cleanup_errors_keep_partial_output() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    use std::os::unix::process::CommandExt;
    let mut fixture = Fixture::new();
    fixture.config["test"] = node(
        "process.stdout.write('stdout before exit'); process.stderr.write('stderr before exit'); require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({complete:true,passed:1,failed:0,errors:0,timeouts:0}));",
    );
    let mut command = fixture.execute("replace");
    // This disposable proof process auto-reaps its children, injecting ECHILD at
    // the real wait boundary without changing the test process's signal handling.
    unsafe {
        command.pre_exec(|| {
            if libc::signal(libc::SIGCHLD, libc::SIG_IGN) == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let value = report(&command.output().unwrap(), 2);
    let evidence = &value["evidence"];
    assert_eq!(evidence["state"], "execution-error", "{value}");
    assert!(evidence["error"].is_string(), "{value}");
    assert!(evidence["cleanupError"].is_string(), "{value}");
    let diagnostic = evidence["diagnostic"].as_str().unwrap();
    assert!(diagnostic.contains("stdout before exit"), "{value}");
    assert!(diagnostic.contains("stderr before exit"), "{value}");
    fixture.clean();
}

// A closed terminal sends SIGHUP to Seshat alone: each job leads its own
// process group, so Seshat must stop it as it does for SIGINT and SIGTERM.
// Under nohup the hangup is ignored and the run completes.
#[cfg(unix)]
#[test]
fn hangup_cancels_the_run_and_stops_its_job_unless_ignored() {
    use std::os::unix::process::CommandExt;
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    // Poll for up to 30 s; `ready` returns its value as soon as one is available.
    let poll = |ready: &dyn Fn() -> Option<i32>| {
        (0..3000).find_map(|_| {
            let value = ready();
            if value.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            value
        })
    };
    for ignored in [false, true] {
        let mut fixture = Fixture::new();
        let marker = fixture.root.join("job.pid");
        // The ignoring run needs a job that ends by itself once the signal has been sent.
        let finish = if ignored {
            "setTimeout(() => require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({complete:true,passed:1,failed:0,errors:0,timeouts:0})), 500)"
        } else {
            "setInterval(() => {}, 1000)"
        };
        fixture.config["test"] = node(&format!(
            "require('fs').writeFileSync({marker:?}, String(process.pid)); {finish}"
        ));
        let mut command = fixture.execute("replace");
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        // Set the disposition either way: the test runner may itself run under nohup.
        let disposition = if ignored {
            libc::SIG_IGN
        } else {
            libc::SIG_DFL
        };
        // SAFETY: the hook only sets a signal disposition before exec, as nohup does.
        unsafe {
            command.pre_exec(move || {
                if libc::signal(libc::SIGHUP, disposition) == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        let job = poll(&|| {
            fs::read_to_string(&marker)
                .ok()?
                .parse()
                .ok()
                .filter(|pid| *pid > 1)
        })
        .expect("job did not publish its PID");
        // SAFETY: the PID belongs to this test's live child.
        unsafe { libc::kill(child.id() as i32, libc::SIGHUP) };
        let output = child.wait_with_output().unwrap();
        // SAFETY: signal 0 only probes the job's PID.
        let stopped = poll(&|| (unsafe { libc::kill(job, 0) } == -1).then_some(0)).is_some();
        if !stopped {
            // SAFETY: the job leads its own process group; do not leave it running.
            unsafe { libc::kill(-job, libc::SIGKILL) };
        }
        assert!(stopped, "the job outlived the run (ignored: {ignored})");
        if ignored {
            let value = report(&output, 0);
            assert_eq!(value["complete"], true, "{value}");
        } else {
            let value = report(&output, 129);
            assert_eq!(value["complete"], false, "{value}");
            assert_eq!(value["cancelled"], true, "{value}");
            assert_eq!(value["signal"], 1, "{value}");
        }
        fixture.clean();
    }
}

#[test]
fn consumed_legacy_evidence_is_released_between_jobs() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    for strategy in ["replace", "switch"] {
        let mut fixture = Fixture::new();
        fixture.config["runner"] = json!("node");
        fixture.config["limit"] = json!(3);
        fs::write(
            fixture.root.join("input/subject.ts"),
            "export const f = (n: number) => n > 0; export const g = (n: number) => n < 1;",
        )
        .unwrap();
        fixture.config["test"] = node(
            r#"
            const fs = require('fs'), path = require('path');
            const receipt = process.env.SESHAT_RECEIPT;
            const names = fs.readdirSync(path.dirname(receipt));
            if (names.filter(n => n.startsWith('node-load-')).length !== 2 || names.some(n => n.startsWith('receipt.json.'))) throw Error('old job artifacts retained');
            fs.writeFileSync(receipt + '.load-1.json', '{}');
            fs.writeFileSync(receipt + '.events-fixture', '{}');
            fs.writeFileSync(receipt, JSON.stringify({complete:true, passed:1, failed:0, errors:0, timeouts:0}));
        "#,
        );
        let result = report(&fixture.execute(strategy).output().unwrap(), 0);
        assert_eq!(result["complete"], true);
        assert_eq!(
            result["outcomes"]
                .as_array()
                .unwrap_or_else(|| panic!("{result}"))
                .len(),
            3
        );
        assert_eq!(result["outcomes"][2]["evidence"]["report"]["passed"], 1);
        fixture.clean();
    }
}

#[test]
fn legacy_artifact_cleanup_failure_stops_new_jobs_and_retains_scope() {
    let _guard = CHILD_PROCESS_LOCK.lock().unwrap();
    for phase in ["build", "test"] {
        let mut fixture = Fixture::new();
        fixture.config["limit"] = json!(3);
        fs::write(
            fixture.root.join("input/subject.ts"),
            "export const f = (n: number) => n > 0; export const g = (n: number) => n < 1;",
        )
        .unwrap();
        fixture.config[phase] = node(
            r#"
            const fs = require('fs'), receipt = process.env.SESHAT_RECEIPT;
            process.stdout.write('diagnostic before cleanup failure');
            fs.writeFileSync(receipt, JSON.stringify({complete:true, passed:1, failed:0, errors:0, timeouts:0}));
            if (Number(process.env.SESHAT_MUTANT_ID) >= 0) fs.mkdirSync(receipt + '.events-failure');
        "#,
        );
        let result = report(&fixture.execute("replace").output().unwrap(), 2);
        assert_eq!(result["complete"], false);
        assert!(result["score"].is_null());
        assert_eq!(
            result["outcomes"]
                .as_array()
                .unwrap_or_else(|| panic!("{result}"))
                .len(),
            3
        );
        assert_eq!(result["outcomes"][0]["verdict"], "execution-error");
        assert_eq!(result["outcomes"][1]["verdict"], "not-run");
        assert_eq!(result["outcomes"][2]["verdict"], "not-run");
        let evidence = &result["outcomes"][0]["evidence"];
        assert!(
            evidence["cleanupError"]
                .as_str()
                .unwrap()
                .contains("job artifacts")
        );
        assert!(
            evidence["diagnostic"]
                .as_str()
                .unwrap()
                .contains("diagnostic before cleanup failure")
        );
        assert_eq!(evidence["report"]["passed"], 1);
        fixture.clean();
    }
}
