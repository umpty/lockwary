#![forbid(unsafe_code)]

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments = std::env::args_os().collect();
    ExitCode::from(lockwary::run(
        arguments,
        &mut io::stdout().lock(),
        &mut io::stderr(),
    ))
}
