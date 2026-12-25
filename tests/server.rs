//! Starts the real server program.
#![cfg(feature = "server")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::{Command, Stdio};

const USAGE: &str = "usage: payments-server <address>\n";

fn program() -> Command {
    Command::new(env!("CARGO_BIN_EXE_payments-server"))
}

/// The exit code and what the program wrote to stdout and stderr.
fn run(command: &mut Command) -> (Option<i32>, String, String) {
    let output = command.output().expect("the program starts");
    let text = |bytes| String::from_utf8(bytes).expect("the program writes UTF-8");
    (output.status.code(), text(output.stdout), text(output.stderr))
}

#[test]
fn s14_usage_without_exactly_one_argument() {
    let usage = (Some(1), String::new(), USAGE.to_string());
    assert_eq!(run(&mut program()), usage);
    assert_eq!(run(program().args(["127.0.0.1:0", "127.0.0.1:0"])), usage);
}

#[test]
fn s14_address_that_cannot_be_used_stops() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    for address in [address.as_str(), "nowhere"] {
        let (code, output, message) = run(program().arg(address));
        assert_eq!((code, output.as_str()), (Some(1), ""), "{address}");
        let start = format!("error: cannot listen on {address}: ");
        assert!(message.starts_with(&start), "{message:?}");
    }
}

#[test]
fn s14_program_serves_on_its_address() {
    let mut server = program().arg("127.0.0.1:0").stdout(Stdio::piped()).spawn().unwrap();
    // The system chose the port, and the first line says which one.
    let mut first_line = String::new();
    BufReader::new(server.stdout.take().unwrap()).read_line(&mut first_line).unwrap();
    let address = first_line.strip_prefix("listening on 127.0.0.1:").map(str::trim_end);
    let answers = address.and_then(|port| port.parse().ok()).map(|port: u16| {
        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.write_all(b"type,client,tx,amount\ndeposit,1,1,5\nbalances\n").unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        let mut answers = String::new();
        client.read_to_string(&mut answers).unwrap();
        answers
    });
    // First, so that a failed check leaves no server behind.
    server.kill().unwrap();
    server.wait().unwrap();
    let expected = "ok\nclient,available,held,total,locked\n1,5.0000,0.0000,5.0000,false\n\n";
    assert_eq!(answers.as_deref(), Some(expected), "{first_line:?}");
}

/// Ctrl-C is the signal `INT`.
#[cfg(unix)]
#[test]
fn s18_ctrl_c_stops_the_program_with_exit_code_0() {
    let mut server = program().arg("127.0.0.1:0").stdout(Stdio::piped()).spawn().unwrap();
    // After this line the program listens, and it watches the signal.
    let mut first_line = String::new();
    BufReader::new(server.stdout.take().unwrap()).read_line(&mut first_line).unwrap();
    let port: u16 = first_line.trim_end().rsplit(':').next().unwrap().parse().unwrap();
    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client.write_all(b"type,client,tx,amount\ndeposit,1,1,5\n").unwrap();
    let mut answer = [0; 3];
    client.read_exact(&mut answer).unwrap();

    let signal = Command::new("kill").args(["-INT", &server.id().to_string()]).status().unwrap();
    assert!(signal.success());
    // The server closes its side, and when the client closes too, the program ends.
    let mut rest = String::new();
    client.read_to_string(&mut rest).unwrap();
    drop(client);
    assert_eq!(server.wait().unwrap().code(), Some(0));
    assert_eq!((answer.as_slice(), rest.as_str()), (b"ok\n".as_slice(), ""));
}
