//! Measures the two ledgers alone, and a server under load. The numbers are in D26.
//!
//! ```sh
//! cargo build --release --features server
//! cargo run --release --features server --example load -- ledgers
//! cargo run --release --features server --example load -- server target/release/payments-server
//! ```
//!
//! Every run checks all answers and the balances at the end, so a lost row is an error.

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use payments_engine::engine::{
    Account, ClaimStep, ClientId, Engine, Rejection, SharedEngine, Transaction, TxId,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime::Builder;
use tokio::task::JoinSet;

type Failure = Box<dyn Error + Send + Sync>;

const USAGE: &str = "usage: load ledgers | load server <path of payments-server>";
const RUNS: u32 = 3;
const THREADS: u32 = 8;
/// Groups for each thread, when only the ledgers are measured.
const LEDGER_GROUPS: u32 = 250_000;
/// Groups for all connections of a server together.
const SERVER_GROUPS: u32 = 300_000;
const CONNECTIONS: [u32; 4] = [1, 8, 100, 1000];
/// The clients of the load with many clients.
const CLIENTS: u32 = 50_000;

#[derive(Clone, Copy)]
enum Load {
    ManyClients,
    OneClient,
}

impl Load {
    const BOTH: [Load; 2] = [Load::ManyClients, Load::OneClient];

    fn name(self) -> &'static str {
        match self {
            Load::ManyClients => "many clients",
            Load::OneClient => "one client",
        }
    }

    fn client(self, group: u32) -> u16 {
        match self {
            Load::ManyClients => {
                u16::try_from(group % CLIENTS + 1).expect("there are fewer clients than IDs")
            }
            Load::OneClient => 1,
        }
    }
}

/// One group is four rows: a deposit of 2, its dispute, its resolve, and a withdrawal of 1. All
/// four are accepted, whatever the other workers do to the same client in between, and the group
/// leaves 1.0000. So the answers and the balances are known before the run.
struct Group {
    client: u16,
    deposit: u32,
    withdrawal: u32,
}

/// The groups of one worker. Every group has its own two IDs.
fn groups(load: Load, worker: u32, count: u32) -> impl Iterator<Item = Group> {
    (0..count).map(move |number| {
        let group = worker * count + number;
        Group { client: load.client(group), deposit: 2 * group + 1, withdrawal: 2 * group + 2 }
    })
}

/// The balances after `count` groups of every worker, as the lines of the output.
fn expected(load: Load, workers: u32, count: u32) -> Vec<String> {
    let mut totals = BTreeMap::<u16, u32>::new();
    for group in (0..workers).flat_map(|worker| groups(load, worker, count)) {
        *totals.entry(group.client).or_default() += 1;
    }
    totals.iter().map(|(client, total)| line(*client, &format!("{total}.0000"), "0.0000")).collect()
}

fn line(client: u16, available: &str, held: &str) -> String {
    format!("{client},{available},{held},{available},false")
}

fn check(what: &str, found: &[String], expected: &[String]) -> Result<(), Failure> {
    if found == expected { Ok(()) } else { Err(format!("{what}: the balances are wrong").into()) }
}

fn report(what: &str, load: Load, run: u32, rows: u32, time: Duration) {
    let millis = time.as_millis().max(1);
    let per_second = u128::from(rows) * 1000 / millis;
    println!("{what}, {}, run {run}: {rows} rows in {millis} ms, {per_second} rows/s", load.name());
}

fn main() -> Result<(), Failure> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().filter_map(|argument| argument.to_str()).collect();
    match arguments.as_slice() {
        ["ledgers"] => measure_ledgers(),
        ["server", program] => {
            let runtime = Builder::new_multi_thread().enable_all().build()?;
            runtime.block_on(measure_server(program))
        }
        _ => Err(USAGE.into()),
    }
}

// The ledgers alone.

fn measure_ledgers() -> Result<(), Failure> {
    for load in Load::BOTH {
        let expected = expected(load, THREADS, LEDGER_GROUPS);
        let rows = THREADS * LEDGER_GROUPS * 4;
        for run in 1..=RUNS {
            let shared = SharedEngine::default();
            let time = apply_on_threads(load, |row| shared.apply(row))?;
            check("locks for each client", &lines(shared.balances().iter()), &expected)?;
            report("ledger with locks for each client", load, run, rows, time);

            let one_lock = Mutex::new(Engine::default());
            let time = apply_on_threads(load, |row| locked(&one_lock)?.apply(row))?;
            let engine = locked(&one_lock)?;
            let copy = |(client, account): (ClientId, &Account)| (client, account.clone());
            let accounts: Vec<_> = engine.accounts().map(copy).collect();
            check("one lock", &lines(accounts.iter()), &expected)?;
            report("ledger with one lock", load, run, rows, time);
        }
    }
    Ok(())
}

/// A lock is only poisoned after a panic, and then the run has failed anyway.
fn locked(engine: &Mutex<Engine>) -> Result<std::sync::MutexGuard<'_, Engine>, Rejection> {
    Ok(engine.lock().expect("no thread panicked under this lock"))
}

fn lines<'a>(accounts: impl Iterator<Item = &'a (ClientId, Account)>) -> Vec<String> {
    let line = |(client, account): &(ClientId, Account)| {
        line(client.0, &account.available().to_string(), &account.held().to_string())
    };
    accounts.map(line).collect()
}

/// Applies the groups of every thread, and returns the time. The rows are made before.
fn apply_on_threads(
    load: Load,
    apply: impl Fn(Transaction) -> Result<(), Rejection> + Sync,
) -> Result<Duration, Failure> {
    let work: Vec<Vec<Transaction>> =
        (0..THREADS).map(|thread| transactions(load, thread)).collect::<Result<_, _>>()?;
    let start = Instant::now();
    let all_accepted = thread::scope(|scope| {
        let apply = &apply;
        let threads: Vec<_> = work
            .into_iter()
            .map(|rows| scope.spawn(move || rows.into_iter().all(|row| apply(row).is_ok())))
            .collect();
        threads.into_iter().all(|thread| thread.join().is_ok_and(|accepted| accepted))
    });
    let time = start.elapsed();
    if all_accepted { Ok(time) } else { Err("a row was not accepted".into()) }
}

fn transactions(load: Load, thread: u32) -> Result<Vec<Transaction>, Failure> {
    let (two, one) = ("2".parse()?, "1".parse()?);
    let mut rows = Vec::new();
    for group in groups(load, thread, LEDGER_GROUPS) {
        let (client, tx) = (ClientId(group.client), group.deposit);
        rows.push(Transaction::Deposit { client, tx: TxId(tx), amount: two });
        rows.push(Transaction::Claim { client, tx: TxId(tx), step: ClaimStep::Dispute });
        rows.push(Transaction::Claim { client, tx: TxId(tx), step: ClaimStep::Resolve });
        rows.push(Transaction::Withdrawal { client, tx: TxId(group.withdrawal), amount: one });
    }
    Ok(rows)
}

// A server. Every run starts the program again, so the ledger is empty.

async fn measure_server(program: &str) -> Result<(), Failure> {
    for load in Load::BOTH {
        for connections in CONNECTIONS {
            let count = SERVER_GROUPS / connections;
            let expected = expected(load, connections, count);
            for run in 1..=RUNS {
                let server = Server::start(program)?;
                let time = send_on_connections(server.address, load, connections, count).await?;
                check("server", &balances(server.address).await?, &expected)?;
                let what = format!("server, {connections} connections");
                report(&what, load, run, connections * count * 4, time);
            }
        }
    }
    Ok(())
}

struct Server {
    program: Child,
    address: SocketAddr,
}

impl Server {
    fn start(program: &str) -> Result<Server, Failure> {
        let mut program = Command::new(program);
        let mut program = program.arg("127.0.0.1:0").stdout(Stdio::piped()).spawn()?;
        let output = program.stdout.take().ok_or("the server has no stdout")?;
        let mut server = Server { program, address: ([127, 0, 0, 1], 0).into() };
        let mut first_line = String::new();
        BufReader::new(output).read_line(&mut first_line)?;
        let address = first_line.trim_end().strip_prefix("listening on ");
        server.address = address.ok_or("the server did not say where it listens")?.parse()?;
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The server may be gone already, and then there is nothing to do.
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// Opens all connections first. Then every connection sends all its rows without waiting, and
/// reads the answers at the same time. Returns the time from the first row to the last answer.
async fn send_on_connections(
    address: SocketAddr,
    load: Load,
    connections: u32,
    count: u32,
) -> Result<Duration, Failure> {
    let mut clients = Vec::new();
    for connection in 0..connections {
        clients.push((TcpStream::connect(address).await?, rows(load, connection, count)));
    }
    let mut tasks = JoinSet::new();
    let start = Instant::now();
    for (client, rows) in clients {
        tasks.spawn(converse(client, rows, count * 4));
    }
    while let Some(ended) = tasks.join_next().await {
        ended??;
    }
    Ok(start.elapsed())
}

fn rows(load: Load, connection: u32, count: u32) -> String {
    let mut rows = String::from("type,client,tx,amount\n");
    for Group { client, deposit, withdrawal } in groups(load, connection, count) {
        rows += &format!(
            "deposit,{client},{deposit},2\n\
             dispute,{client},{deposit}\n\
             resolve,{client},{deposit}\n\
             withdrawal,{client},{withdrawal},1\n"
        );
    }
    rows
}

async fn converse(client: TcpStream, rows: String, answers: u32) -> Result<(), Failure> {
    let (mut input, mut output) = client.into_split();
    let send = async {
        output.write_all(rows.as_bytes()).await?;
        output.shutdown().await
    };
    let mut received = String::new();
    let (sent, read) = tokio::join!(send, input.read_to_string(&mut received));
    sent?;
    read?;
    let all_came = received.len() == 3 * usize::try_from(answers)?;
    let all_ok = all_came && received.lines().all(|answer| answer == "ok");
    if all_ok { Ok(()) } else { Err("a row was not accepted, or an answer is missing".into()) }
}

/// The balances of the server, without the header and the empty line at the end.
async fn balances(address: SocketAddr) -> Result<Vec<String>, Failure> {
    let mut client = TcpStream::connect(address).await?;
    client.write_all(b"balances\n").await?;
    client.shutdown().await?;
    let mut report = String::new();
    client.read_to_string(&mut report).await?;
    Ok(report.lines().skip(1).filter(|line| !line.is_empty()).map(str::to_string).collect())
}
