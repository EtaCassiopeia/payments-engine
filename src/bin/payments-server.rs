use std::env;
use std::ffi::OsString;
use std::future::pending;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;

use payments_engine::server::{self, Times};
use tokio::net::TcpListener;
use tokio::runtime::Builder;
use tokio::signal;

fn main() -> ExitCode {
    let Err(message) = run() else { return ExitCode::SUCCESS };
    // If stderr is broken too, only the exit code is left to tell it.
    let _ = writeln!(io::stderr(), "{message}");
    ExitCode::FAILURE
}

fn run() -> Result<(), String> {
    const USAGE: &str = "usage: payments-server <address>";
    let address = only_argument().ok_or(USAGE)?;
    let address = address.to_str().ok_or(USAGE)?;
    let runtime = Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| format!("error: cannot start: {error}"))?;
    runtime.block_on(async {
        let listener = TcpListener::bind(address)
            .await
            .map_err(|error| format!("error: cannot listen on {address}: {error}"))?;
        // The real address, because with port 0 the system chooses the port. The server also
        // works if nobody can read this.
        if let Ok(address) = listener.local_addr() {
            let _ = writeln!(io::stdout(), "listening on {address}");
        }
        // If the signal cannot be watched, the server still runs. It just has no clean stop.
        let ctrl_c = async {
            if signal::ctrl_c().await.is_err() {
                pending::<()>().await;
            }
        };
        server::listen(listener, Arc::default(), Times::default(), ctrl_c)
            .await
            .map_err(|error| format!("error: {error}"))
    })
}

fn only_argument() -> Option<OsString> {
    let mut arguments = env::args_os().skip(1);
    let first = arguments.next()?;
    if arguments.next().is_none() { Some(first) } else { None }
}
