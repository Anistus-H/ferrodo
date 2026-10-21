//! Entry point for the `fdo` binary.

use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", err.report());
            ExitCode::from(err.exit_code())
        }
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "run() gets real fallible work when the CLI is added"
)]
fn run() -> ferrodo::Result<()> {
    eprintln!("fdo: not implemented yet");
    Ok(())
}
