//! Entry point for the `fdo` binary.

use std::process::ExitCode;

fn main() -> ExitCode {
    match ferrodo::cli::main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", err.report());
            ExitCode::from(err.exit_code())
        }
    }
}
