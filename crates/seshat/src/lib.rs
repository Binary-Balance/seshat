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

fn write_output(output: &str, status: u8) -> ExitCode {
    match io::stdout().lock().write_all(output.as_bytes()) {
        Ok(()) => status.into(),
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "seshat: write report: {error}");
            2.into()
        }
    }
}
