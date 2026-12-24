//! Starts the real program.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const USAGE: &str = "usage: payments-engine <file.csv>\n";

fn program() -> Command {
    Command::new(env!("CARGO_BIN_EXE_payments-engine"))
}

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples").join(name)
}

fn run(command: &mut Command) -> (Option<i32>, String, String) {
    let Output { status, stdout, stderr } = command.output().expect("the program starts");
    let text = |bytes| String::from_utf8(bytes).expect("the program writes UTF-8");
    (status.code(), text(stdout), text(stderr))
}

/// Every `name.csv` has its balances in `name.out` and its reports in `name.err`.
#[test]
fn samples_give_the_expected_output() {
    let mut count = 0;
    for entry in fs::read_dir(sample("")).unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_some_and(|extension| extension == "csv") {
            let expected = |extension| {
                let path = file.with_extension(extension);
                fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
            };
            let (code, output, reports) = run(program().arg(&file));
            assert_eq!(output, expected("out"), "{file:?}");
            assert_eq!(reports, expected("err"), "{file:?}");
            assert_eq!(code, Some(0), "{file:?}");
            count += 1;
        }
    }
    assert!(count > 0, "no samples found");
}

#[test]
fn e3_missing_file_stops() {
    let (code, output, message) = run(program().arg(sample("missing.csv")));
    assert_eq!((code, output.as_str()), (Some(1), ""));
    assert!(message.starts_with("error: cannot open the file: "), "{message:?}");
}

#[test]
fn e3_folder_instead_of_file_stops() {
    let (code, output, message) = run(program().arg(sample("")));
    assert_eq!((code, output.as_str()), (Some(1), ""));
    assert!(message.starts_with("error: "), "{message:?}");
}

#[test]
fn e3_wrong_header_stops() {
    // The expected balances of a sample are a CSV file too, but without the columns we need.
    let result = run(program().arg(sample("claims.out")));
    assert_eq!(result, (Some(1), String::new(), "error: column `type` is missing\n".to_string()));
}

#[test]
fn e4_no_argument_prints_usage() {
    assert_eq!(run(&mut program()), (Some(1), String::new(), USAGE.to_string()));
}

#[test]
fn e4_two_arguments_print_usage() {
    let result = run(program().arg(sample("claims.csv")).arg("other.csv"));
    assert_eq!(result, (Some(1), String::new(), USAGE.to_string()));
}

/// A stream that nobody reads, so every write to it fails.
#[cfg(unix)]
fn closed_stream() -> std::process::Stdio {
    let (ours, _closed) = std::os::unix::net::UnixStream::pair().expect("a pair of sockets");
    // Closing the other end is not enough: on macOS, a program that another test starts at the
    // same moment can keep it open.
    ours.shutdown(std::net::Shutdown::Write).expect("the stream is open");
    std::os::fd::OwnedFd::from(ours).into()
}

#[cfg(unix)]
#[test]
fn e5_closed_output_gives_exit_code_1() {
    let (code, _, message) = run(program().arg(sample("claims.csv")).stdout(closed_stream()));
    assert_eq!(code, Some(1));
    assert!(message.starts_with("error: cannot write the balances: "), "{message:?}");
}

#[cfg(unix)]
#[test]
fn e7_closed_reports_give_exit_code_1_and_balances() {
    let (code, output, _) = run(program().arg(sample("skipped_rows.csv")).stderr(closed_stream()));
    assert_eq!(code, Some(1));
    assert_eq!(output, fs::read_to_string(sample("skipped_rows.out")).unwrap());
}

#[test]
fn i9_same_input_gives_same_output() {
    // Many clients, because a random order would be easy to miss with only a few.
    let rows: String = (0..500).map(|id| format!("deposit,{},{id},1\n", 500 - id)).collect();
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("many_clients.csv");
    fs::write(&file, format!("type,client,tx,amount\n{rows}")).unwrap();

    let first = run(program().arg(&file));
    assert_eq!(first.1.lines().count(), 501);
    for _ in 0..5 {
        assert_eq!(run(program().arg(&file)), first);
    }
}
