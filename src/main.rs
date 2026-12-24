use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::process::ExitCode;

use payments_engine::batch;

fn main() -> ExitCode {
    let Err(message) = run() else { return ExitCode::SUCCESS };
    // If stderr is broken too, only the exit code is left to tell it.
    let _ = writeln!(io::stderr(), "{message}");
    ExitCode::FAILURE
}

fn run() -> Result<(), String> {
    let file = only_argument().ok_or("usage: payments-engine <file.csv>")?;
    let input =
        File::open(file).map_err(|error| format!("error: cannot open the file: {error}"))?;
    batch::run(input, io::stdout().lock(), io::stderr().lock())
        .map_err(|error| format!("error: {error}"))
}

fn only_argument() -> Option<OsString> {
    let mut arguments = env::args_os().skip(1);
    let first = arguments.next()?;
    if arguments.next().is_none() { Some(first) } else { None }
}
