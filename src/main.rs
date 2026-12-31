//! Entry point for the `fdo` binary.

use std::process::ExitCode;

fn main() -> ExitCode {
    ferrodo::cli::install_crash_hook();
    ferrodo::cli::run()
}
