// Both command entry points share private modules; only entry functions are public.
mod analysis;
mod assessment;
mod cli;
mod coverage;
mod execution;
mod proof;
pub use cli::main as cli_main;
pub use proof::main as proof_main;
use std::{
    io::{self, Write},
    process::ExitCode,
};

/// A quality threshold failed.
const EXIT_THRESHOLD_FAILED: u8 = 1;
/// The run, its arguments or its output is incomplete.
const EXIT_INCOMPLETE: u8 = 2;

fn exit_status(signal: usize, complete: bool) -> u8 {
    if signal != 0 {
        #[cfg(unix)]
        {
            128 + signal as u8
        }
        #[cfg(windows)]
        {
            // Windows console control events do not have POSIX signal exit codes.
            EXIT_INCOMPLETE
        }
    } else if complete {
        0
    } else {
        EXIT_INCOMPLETE
    }
}

fn write_output(output: &str, status: u8) -> ExitCode {
    match io::stdout().lock().write_all(output.as_bytes()) {
        Ok(()) => status.into(),
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "seshat: write report: {error}");
            EXIT_INCOMPLETE.into()
        }
    }
}
