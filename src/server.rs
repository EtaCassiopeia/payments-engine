//! The server: it accepts clients, and for each connection lines go in and answers come out
//! (S1 to S14).

use std::convert::Infallible;
use std::io;
use std::mem;
use std::sync::Arc;
use std::time::Duration;

use thiserror::Error;
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, BufWriter,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::sleep;
use tower::limit::ConcurrencyLimit;
use tower::{Service, ServiceExt, service_fn};

use crate::batch::{self, Skipped};
use crate::engine::{SharedEngine, Transaction};
use crate::reader::{BadRow, Line, LineReader};

const MAX_CONNECTIONS: usize = 1000;
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);
/// Without the `\n`.
const MAX_LINE: u16 = 1024;
/// So many bytes of answers wait at most for one client (S3).
const MAX_ANSWERS: usize = 8 * 1024;

/// The balances may be wrong after this, so the server does not go on (S13).
#[derive(Debug, Error)]
#[error("a connection panicked")]
pub struct ConnectionPanicked;

/// Serves the clients of `listener`. It returns only when a connection panicked.
pub async fn listen(listener: TcpListener, ledger: Arc<SharedEngine>) -> ConnectionPanicked {
    accept_all(&listener, ConcurrencyLimit::new(connection(ledger), MAX_CONNECTIONS)).await
}

/// What the server does with one client.
fn connection(
    ledger: Arc<SharedEngine>,
) -> impl Service<TcpStream, Response = (), Error = Infallible, Future: Send + 'static> {
    service_fn(move |stream: TcpStream| {
        let ledger = Arc::clone(&ledger);
        async move {
            let (input, output) = stream.into_split();
            serve(&ledger, input, output).await;
            Ok(())
        }
    })
}

/// `connections` has the limit. It is ready when there is a free place.
async fn accept_all<S>(listener: &TcpListener, mut connections: S) -> ConnectionPanicked
where
    S: Service<TcpStream, Response = (), Error = Infallible>,
    S::Future: Send + 'static,
{
    // All connections are in here, so we see a panic while we wait for anything else (S13).
    let mut tasks = JoinSet::new();
    let mut failing = false;
    loop {
        tokio::select! {
            stream = next_client(listener, &mut connections, &mut failing) => {
                tasks.spawn(connections.call(stream));
            }
            Some(ended) = tasks.join_next() => {
                // We stop no task, so an error is a panic.
                if ended.is_err() {
                    return ConnectionPanicked;
                }
            }
        }
    }
}

/// Waits for a free place first, and only then for a client. So a full server accepts nobody,
/// and new clients wait in the queue of the system (S11).
async fn next_client<S>(
    listener: &TcpListener,
    connections: &mut S,
    failing: &mut bool,
) -> TcpStream
where
    S: Service<TcpStream, Error = Infallible>,
{
    let Ok(_) = connections.ready().await;
    let (stream, _) = until_ok(|| listener.accept(), failing, &mut io::stderr()).await;
    stream
}

/// Tries until it works. A failure such as too many open files can pass, so the server does not
/// stop, and the pause keeps it from trying at full speed (S12). `failing` is kept between
/// calls, so that only the first failure in a row is reported.
async fn until_ok<T, F: Future<Output = io::Result<T>>>(
    mut attempt: impl FnMut() -> F,
    failing: &mut bool,
    reports: &mut impl io::Write,
) -> T {
    loop {
        match attempt().await {
            Ok(value) => {
                *failing = false;
                return value;
            }
            Err(error) => {
                if !mem::replace(failing, true) {
                    // If stderr is broken, there is nobody to tell.
                    let _ = writeln!(reports, "cannot accept a connection, trying again: {error}");
                }
                sleep(ACCEPT_PAUSE).await;
            }
        }
    }
}

/// Serves one connection until its input ends, a rule closes it, or the client is gone.
pub async fn serve(
    ledger: &SharedEngine,
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite + Unpin,
) {
    let input = BufReader::new(input);
    // When it is full, a write waits until the client took the answers. In that time we read no
    // line, so the answers of one connection never need more memory than this (S4).
    let output = BufWriter::with_capacity(MAX_ANSWERS, output);
    // An error means that the client is gone. There is nobody to tell, and the server goes on (S9).
    let _client_is_gone = talk(ledger, input, output).await;
}

async fn talk(
    ledger: &SharedEngine,
    mut input: BufReader<impl AsyncRead + Unpin>,
    mut output: BufWriter<impl AsyncWrite + Unpin>,
) -> io::Result<()> {
    if let Some(reason) = answer_lines(ledger, &mut input, &mut output).await? {
        output.write_all(format!("error: {reason}\n").as_bytes()).await?;
    }
    output.shutdown().await?;
    // After an error the client may still be sending. If we closed with input that we did not
    // read, the system would reset the connection, and the client could lose its answers (S10).
    tokio::io::copy(&mut input, &mut tokio::io::sink()).await?;
    Ok(())
}

/// Answers line after line, until the input ends. If the connection must close before that,
/// this returns the reason for the client.
async fn answer_lines(
    ledger: &SharedEngine,
    input: &mut BufReader<impl AsyncRead + Unpin>,
    output: &mut BufWriter<impl AsyncWrite + Unpin>,
) -> io::Result<Option<String>> {
    let (mut reader, mut line, mut number) = (LineReader::default(), Vec::new(), 0_u64);
    loop {
        number += 1;
        // The next read would wait for the client, so the client gets its answers first (S3).
        if !input.buffer().contains(&b'\n') {
            output.flush().await?;
        }
        line.clear();
        // The longest line and its `\n`. So a line that fills this without a `\n` is too long.
        let longest = u64::from(MAX_LINE) + 1;
        (&mut *input).take(longest).read_until(b'\n', &mut line).await?;
        let Some(text) = line.strip_suffix(b"\n") else {
            return Ok(match line.len() {
                0 => None,
                length if length > usize::from(MAX_LINE) => {
                    Some(format!("line {number} is longer than {MAX_LINE} bytes"))
                }
                // The rest may be missing, so we do not apply it (S8).
                _ => Some(format!("line {number} has no line end")),
            });
        };
        if text.trim_ascii() == b"balances" {
            send_balances(ledger, output).await?;
            continue;
        }
        match reader.read(number, text) {
            Err(error) => return Ok(Some(error.to_string())),
            Ok(Line::Blank | Line::Header) => {}
            Ok(Line::Row(row)) => {
                let answer = match apply(ledger, row) {
                    Ok(()) => "ok\n".to_string(),
                    Err(skipped) => format!("line {number}: {skipped}\n"),
                };
                output.write_all(answer.as_bytes()).await?;
            }
        }
    }
}

fn apply(ledger: &SharedEngine, row: Result<Transaction, BadRow>) -> Result<(), Skipped> {
    let transaction = row?;
    let skipped = Skipped::by_engine(&transaction);
    ledger.apply(transaction).map_err(skipped)
}

async fn send_balances(
    ledger: &SharedEngine,
    output: &mut BufWriter<impl AsyncWrite + Unpin>,
) -> io::Result<()> {
    // The copy is from one moment (S5). It lives until the client took the whole report.
    let accounts = ledger.balances();
    output.write_all(batch::BALANCES_HEADER.as_bytes()).await?;
    for (client, account) in &accounts {
        output.write_all(batch::balance_row(*client, account).as_bytes()).await?;
    }
    output.write_all(b"\n").await
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::pin::Pin;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::task::{Context, Poll};
    use std::time::Instant;

    use tokio::io::{DuplexStream, ReadBuf, duplex};
    use tokio::task::{JoinHandle, yield_now};
    use tokio::time::timeout;

    use super::*;

    const HEADER: &str = "type,client,tx,amount\n";
    const BALANCES: &str = "client,available,held,total,locked\n";

    fn run<T>(test: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(test)
    }

    /// Starts a server with real sockets and a limit, and returns its address.
    async fn start(ledger: &Arc<SharedEngine>, limit: usize) -> SocketAddr {
        start_with(ConcurrencyLimit::new(connection(Arc::clone(ledger)), limit)).await.0
    }

    async fn start_with<S>(connections: S) -> (SocketAddr, JoinHandle<ConnectionPanicked>)
    where
        S: Service<TcpStream, Response = (), Error = Infallible> + Send + 'static,
        S::Future: Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        (address, tokio::spawn(async move { accept_all(&listener, connections).await }))
    }

    /// Fails the test, so that it does not hang, if `step` takes too long.
    async fn soon<T>(step: impl Future<Output = T>) -> T {
        timeout(Duration::from_secs(10), step).await.expect("this takes less than 10 seconds")
    }

    /// Sends the lines and reads exactly the expected answers. The connection stays open.
    async fn exchange(client: &mut TcpStream, lines: &str, answers: &str) {
        client.write_all(lines.as_bytes()).await.unwrap();
        let mut received = vec![0; answers.len()];
        soon(client.read_exact(&mut received)).await.unwrap();
        assert_eq!(String::from_utf8(received).unwrap(), answers);
    }

    /// Sends the whole input at once, and returns everything that the server sent.
    fn session(ledger: &SharedEngine, input: impl AsRef<[u8]>) -> String {
        let mut output = Vec::new();
        run(serve(ledger, input.as_ref(), &mut output));
        String::from_utf8(output).unwrap()
    }

    /// Lets every task run until all of them wait.
    async fn settle() {
        for _ in 0..1000 {
            yield_now().await;
        }
    }

    /// Keeps every write to the client apart.
    #[derive(Clone, Default)]
    struct Writes(Arc<Mutex<Vec<String>>>);

    impl Writes {
        fn all(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    impl AsyncWrite for Writes {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut Context,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            self.0.lock().unwrap().push(String::from_utf8(bytes.to_vec()).unwrap());
            Poll::Ready(Ok(bytes.len()))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    /// A client that is gone: reading and sending fail.
    struct Gone;

    impl AsyncRead for Gone {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context,
            _: &mut ReadBuf,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()))
        }
    }

    impl AsyncWrite for Gone {
        fn poll_write(self: Pin<&mut Self>, _: &mut Context, _: &[u8]) -> Poll<io::Result<usize>> {
            Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()))
        }

        // As for a socket, only sending bytes shows that the client is gone.
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    /// Starts a connection as its own task. Returns the two ends of the client.
    fn connect(
        ledger: &Arc<SharedEngine>,
        pipe: usize,
    ) -> (DuplexStream, DuplexStream, JoinHandle<()>) {
        let (to_server, input) = duplex(pipe);
        let (output, from_server) = duplex(pipe);
        let ledger = Arc::clone(ledger);
        let server = tokio::spawn(async move { serve(&ledger, input, output).await });
        (to_server, from_server, server)
    }

    #[test]
    fn s1_each_connection_has_its_own_header_and_line_numbers() {
        let ledger = SharedEngine::default();
        assert_eq!(session(&ledger, "type,client,tx,amount\ndeposit,1,1,5\n"), "ok\n");
        let other = "\namount,tx,client,type\n\n5,1,1,deposit\n7,2,2,deposit\n";
        let answers = "line 4: refused: transaction ID was already used\nok\n";
        assert_eq!(session(&ledger, other), answers);
    }

    #[test]
    fn s1_balances_is_never_the_header() {
        let ledger = SharedEngine::default();
        let answers = session(&ledger, format!("balances\n{HEADER}deposit,1,1,5\n"));
        assert_eq!(answers, format!("{BALANCES}\nok\n"));
    }

    #[test]
    fn s2_every_row_gets_one_answer_in_order() {
        let rows = "deposit,1,1,5\n\
            withdrawal,1,2,9\n\
            \n\
            resolve,1,1\n\
            Deposit,1,3,5\r\n\
            dispute,1,1\n";
        let answers = "ok\n\
            line 3: refused: not enough available funds\n\
            line 5: ignored: deposit is not disputed\n\
            line 6: bad row: unknown type\n\
            ok\n";
        assert_eq!(session(&SharedEngine::default(), format!("{HEADER}{rows}")), answers);
    }

    #[test]
    fn s2_skipped_rows_get_the_text_of_the_file_command() {
        let file = format!("{HEADER}deposit,1,1,5\nwithdrawal,1,2,9\nresolve,1,1\nx\n");
        let mut reports = Vec::new();
        batch::run(file.as_bytes(), Vec::new(), &mut reports).unwrap();
        let answers = session(&SharedEngine::default(), &file);
        assert_eq!(answers, format!("ok\n{}", String::from_utf8(reports).unwrap()));
    }

    #[test]
    fn s2_many_rows_in_one_write_are_all_answered() {
        let (mut rows, mut answers) = (HEADER.to_string(), String::new());
        for line in 2..=10_001 {
            // Every fifth row uses the ID of the row before it.
            let (tx, repeated) = if line % 5 == 0 { (line - 1, true) } else { (line, false) };
            rows += &format!("deposit,{},{tx},1\n", line % 100);
            answers += &match repeated {
                true => format!("line {line}: refused: transaction ID was already used\n"),
                false => "ok\n".to_string(),
            };
        }
        let received = run(async {
            let (mut to_server, mut from_server, server) =
                connect(&Arc::new(SharedEngine::default()), 1 << 20);
            to_server.write_all(rows.as_bytes()).await.unwrap();
            drop(to_server);
            server.await.unwrap();
            // The client reads only now.
            let mut received = String::new();
            from_server.read_to_string(&mut received).await.unwrap();
            received
        });
        assert_eq!(received, answers);
    }

    #[test]
    fn s3_answers_of_waiting_lines_are_sent_together() {
        let writes = Writes::default();
        let rows = format!("{HEADER}deposit,1,1,5\ndeposit,1,1,5\ndeposit,1,2,5\n");
        run(serve(&SharedEngine::default(), rows.as_bytes(), writes.clone()));
        let together = "ok\nline 3: refused: transaction ID was already used\nok\n";
        assert_eq!(writes.all(), [together]);
    }

    #[test]
    fn s3_half_a_line_does_not_hold_answers_back() {
        run(async {
            let (writes, ledger) = (Writes::default(), Arc::new(SharedEngine::default()));
            let (mut to_server, input) = duplex(1024);
            let output = writes.clone();
            let server = tokio::spawn(async move { serve(&ledger, input, output).await });

            let sent = format!("{HEADER}deposit,1,1,5\ndeposit,1,2");
            to_server.write_all(sent.as_bytes()).await.unwrap();
            settle().await;
            assert_eq!(writes.all(), ["ok\n"]);

            to_server.write_all(b",5\n").await.unwrap();
            settle().await;
            assert_eq!(writes.all(), ["ok\n", "ok\n"]);
            drop(to_server);
            server.await.unwrap();
        });
    }

    #[test]
    fn s3_full_buffer_is_sent_before_the_end() {
        let (writes, ledger) = (Writes::default(), SharedEngine::default());
        let deposits: String = (1..=1000).map(|n| format!("deposit,{n},{n},1\n")).collect();
        session(&ledger, format!("{HEADER}{deposits}"));
        // One line, so nothing but the full buffer sends a part of the answer.
        run(serve(&ledger, b"balances\n".as_slice(), writes.clone()));
        let writes = writes.all();
        assert!(writes.len() > 2, "{}", writes.len());
        assert!(writes.iter().all(|write| write.len() <= MAX_ANSWERS));
        assert_eq!(writes.concat().lines().count(), 1002);
    }

    #[test]
    fn s4_server_reads_no_more_while_answers_are_not_taken() {
        let ledger = Arc::new(SharedEngine::default());
        let deposits: String = (1..=200).map(|n| format!("deposit,{n},{n},1\n")).collect();
        session(&ledger, format!("{HEADER}{deposits}"));
        // All lines are there at once, so only the full buffer can stop the server.
        let lines = format!("{}{HEADER}deposit,999,999,1\n", "balances\n".repeat(300));
        run(async {
            let (output, mut from_server) = duplex(64);
            let shared = Arc::clone(&ledger);
            let server = tokio::spawn(async move {
                serve(&shared, lines.as_bytes(), output).await;
            });
            // The client reads nothing, so the server has not come to the last line.
            settle().await;
            assert!(!server.is_finished());
            assert_eq!(ledger.balances().len(), 200);

            let mut received = String::new();
            from_server.read_to_string(&mut received).await.unwrap();
            server.await.unwrap();
            assert_eq!(received.matches(BALANCES).count(), 300);
            assert_eq!(received.lines().count(), 300 * 202 + 1);
            assert_eq!(ledger.balances().len(), 201);
        });
    }

    #[test]
    fn s5_balances_at_any_time() {
        let rows = "deposit,2,1,5\ndeposit,1,2,7.5\ndispute,2,1\n";
        let mut file_output = Vec::new();
        batch::run(format!("{HEADER}{rows}").as_bytes(), &mut file_output, Vec::new()).unwrap();
        let report = String::from_utf8(file_output).unwrap();
        assert_eq!(
            report,
            format!("{BALANCES}1,7.5000,0.0000,7.5000,false\n2,0.0000,5.0000,5.0000,false\n")
        );

        let ledger = SharedEngine::default();
        let answers = session(&ledger, format!("balances\n{HEADER}{rows} balances \r\n"));
        assert_eq!(answers, format!("{BALANCES}\nok\nok\nok\n{report}\n"));
    }

    #[test]
    fn s6_header_fault_closes_the_connection() {
        let ledger = SharedEngine::default();
        let answers = session(&ledger, "type,client,tx\ndeposit,1,1,5\n");
        assert_eq!(answers, "error: column `amount` is missing\n");
        assert_eq!(session(&ledger, "balances\n"), format!("{BALANCES}\n"));
    }

    #[test]
    fn s6_line_break_in_a_field_closes_only_this_connection() {
        let ledger = SharedEngine::default();
        let rows = "deposit,1,1,5\ndeposit,1,2,\"5\ndeposit,1,3,5\n";
        let answers = session(&ledger, format!("{HEADER}{rows}"));
        assert_eq!(answers, "ok\nerror: line break inside a field, at or after line 3\n");

        let answers = session(&ledger, format!("{HEADER}deposit,1,4,1\nbalances\n"));
        assert_eq!(answers, format!("ok\n{BALANCES}1,6.0000,0.0000,6.0000,false\n\n"));
    }

    #[test]
    fn s7_longest_line_is_read() {
        let row = format!("deposit,1,1,5{}", " ".repeat(1024 - 13));
        assert_eq!(row.len(), 1024);
        let answers = session(&SharedEngine::default(), format!("{HEADER}{row}\ndeposit,1,2,5\n"));
        assert_eq!(answers, "ok\nok\n");
    }

    #[test]
    fn s7_longer_line_closes_the_connection() {
        let ledger = SharedEngine::default();
        let row = format!("deposit,1,1,5{}", " ".repeat(1025 - 13));
        for end in ["\ndeposit,1,2,5\n", "", &"x".repeat(5000)] {
            let answers = session(&ledger, format!("{HEADER}deposit,1,3,5\n{row}{end}"));
            assert!(answers.ends_with("\nerror: line 3 is longer than 1024 bytes\n"), "{answers}");
        }
        let balances = format!("{BALANCES}1,5.0000,0.0000,5.0000,false\n\n");
        assert_eq!(session(&ledger, "balances\n"), balances);
    }

    #[test]
    fn s8_last_line_without_line_end_is_not_applied() {
        let ledger = SharedEngine::default();
        let answers = session(&ledger, format!("{HEADER}deposit,1,1,5\ndeposit,1,2,5"));
        assert_eq!(answers, "ok\nerror: line 3 has no line end\n");
        assert_eq!(session(&ledger, "balances"), "error: line 1 has no line end\n");
        let balances = format!("{BALANCES}1,5.0000,0.0000,5.0000,false\n\n");
        assert_eq!(session(&ledger, "balances\n"), balances);
    }

    #[test]
    fn s9_client_that_is_gone_ends_only_its_connection() {
        let ledger = SharedEngine::default();
        // Sending fails. The row was applied before.
        run(serve(&ledger, format!("{HEADER}deposit,1,1,5\n").as_bytes(), Gone));
        // Reading fails.
        let mut output = Vec::new();
        run(serve(&ledger, Gone, &mut output));
        assert_eq!(output, b"");

        let balances = format!("{BALANCES}1,5.0000,0.0000,5.0000,false\n\n");
        assert_eq!(session(&ledger, "balances\n"), balances);
    }

    #[test]
    fn s5_balances_show_the_rows_of_other_connections() {
        run(async {
            let address = start(&Arc::default(), 10).await;
            let mut first = TcpStream::connect(address).await.unwrap();
            let mut second = TcpStream::connect(address).await.unwrap();
            exchange(&mut first, &format!("{HEADER}deposit,1,1,5\n"), "ok\n").await;
            exchange(&mut second, "amount,type,tx,client\n2.5,deposit,2,1\n", "ok\n").await;
            let balances = format!("{BALANCES}1,7.5000,0.0000,7.5000,false\n\n");
            exchange(&mut first, "balances\n", &balances).await;
            exchange(&mut second, "balances\n", &balances).await;
        });
    }

    #[test]
    fn s10_client_that_still_sends_after_an_error_gets_the_error() {
        run(async {
            let address = start(&Arc::default(), 10).await;
            let mut client = TcpStream::connect(address).await.unwrap();
            client.write_all(b"type,client,tx\n").await.unwrap();
            // Much more than the buffers of the system hold, so the server must take it.
            let rows = "deposit,1,1,5\n".repeat(300_000);
            soon(client.write_all(rows.as_bytes())).await.unwrap();
            client.shutdown().await.unwrap();

            let mut answers = String::new();
            soon(client.read_to_string(&mut answers)).await.unwrap();
            assert_eq!(answers, "error: column `amount` is missing\n");
        });
    }

    #[test]
    fn s10_no_answer_comes_after_the_error() {
        let ledger = SharedEngine::default();
        let lines = format!("{HEADER}deposit,1,1,5\ndeposit,1,2,\"5\ndeposit,1,3,5\nbalances\n");
        let answers = session(&ledger, lines);
        assert_eq!(answers, "ok\nerror: line break inside a field, at or after line 3\n");
        let balances = format!("{BALANCES}1,5.0000,0.0000,5.0000,false\n\n");
        assert_eq!(session(&ledger, "balances\n"), balances);
    }

    #[test]
    fn s11_full_server_serves_the_next_client_only_after_one_left() {
        run(async {
            let address = start(&Arc::default(), 1).await;
            let mut first = TcpStream::connect(address).await.unwrap();
            exchange(&mut first, &format!("{HEADER}deposit,1,1,5\n"), "ok\n").await;

            // The system takes the connection, but the server does not serve it yet.
            let mut second = TcpStream::connect(address).await.unwrap();
            second.write_all(format!("{HEADER}deposit,2,2,5\n").as_bytes()).await.unwrap();
            let mut answer = [0; 3];
            let waiting = timeout(Duration::from_millis(300), second.read_exact(&mut answer));
            assert!(waiting.await.is_err());

            drop(first);
            soon(second.read_exact(&mut answer)).await.unwrap();
            assert_eq!(&answer, b"ok\n");
        });
    }

    #[test]
    fn s12_failed_accept_is_tried_again_after_a_pause() {
        let attempts = AtomicU32::new(0);
        let (mut failing, mut reports) = (false, Vec::new());
        let start = Instant::now();
        let attempt = || async {
            match attempts.fetch_add(1, Ordering::Relaxed) {
                0 | 1 | 3 => Err(io::Error::other("too many open files")),
                _ => Ok("a client"),
            }
        };
        assert_eq!(run(until_ok(attempt, &mut failing, &mut reports)), "a client");
        assert_eq!(attempts.load(Ordering::Relaxed), 3);
        assert!(start.elapsed() >= 2 * ACCEPT_PAUSE);
        // Two failures in a row give one line.
        let line = "cannot accept a connection, trying again: too many open files\n";
        assert_eq!(String::from_utf8(reports.clone()).unwrap(), line);

        // A failure after a client is the first of a new row.
        assert_eq!(run(until_ok(attempt, &mut failing, &mut reports)), "a client");
        assert_eq!(String::from_utf8(reports).unwrap(), line.repeat(2));
    }

    #[test]
    fn s12_failure_is_not_reported_again_when_the_wait_starts_again() {
        // A connection that ends makes the server start its wait for a client again.
        let (mut failing, mut reports) = (true, Vec::new());
        let attempts = AtomicU32::new(0);
        let attempt = || async {
            match attempts.fetch_add(1, Ordering::Relaxed) {
                0 => Err(io::Error::other("too many open files")),
                _ => Ok(()),
            }
        };
        run(until_ok(attempt, &mut failing, &mut reports));
        assert_eq!(reports, b"");
        assert!(!failing);
    }

    #[test]
    fn s13_panic_stops_the_server_while_it_waits_for_a_client() {
        run(async {
            let panics = service_fn(|_: TcpStream| async { panic!("made by the test") });
            let (address, server) = start_with(ConcurrencyLimit::new(panics, 10)).await;
            let _client = TcpStream::connect(address).await.unwrap();
            soon(server).await.unwrap();
        });
    }

    #[test]
    fn s13_panic_stops_the_server_while_it_is_full() {
        run(async {
            let panics_later = service_fn(|mut stream: TcpStream| async move {
                stream.read_u8().await.unwrap();
                panic!("made by the test")
            });
            let (address, server) = start_with(ConcurrencyLimit::new(panics_later, 1)).await;
            let mut client = TcpStream::connect(address).await.unwrap();
            // The only place is taken now, so the server waits for a free one.
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!server.is_finished());
            client.write_all(b"x").await.unwrap();
            soon(server).await.unwrap();
        });
    }
}
