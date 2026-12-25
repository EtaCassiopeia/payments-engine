//! One connection: lines go in and answers come out (S1 to S10, S15 to S18).

use std::borrow::Cow;
use std::future::pending;
use std::io;
use std::time::Duration;

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, BufWriter,
};
use tokio::sync::watch;
use tokio::time::timeout;

use crate::batch::{self, Skipped};
use crate::engine::{SharedEngine, Transaction};
use crate::reader::{BadRow, Line, LineReader, without_mark};

/// Without the `\n`.
const MAX_LINE: u16 = 1024;
/// So many bytes of answers wait at most for one client (S3).
pub(super) const MAX_ANSWERS: usize = 8 * 1024;

/// Serves one connection until its input ends, a rule closes it, the client is gone, or the
/// server stops. `time` is `Times::client`.
pub(super) async fn serve(
    ledger: &SharedEngine,
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite + Unpin,
    time: Duration,
    stop: watch::Receiver<bool>,
) {
    let input = BufReader::new(input);
    // When it is full, a write waits until the client took the answers. In that time we read no
    // line, so the answers of one connection never need more memory than this (S4).
    let output = BufWriter::with_capacity(MAX_ANSWERS, output);
    let mut connection = Connection { ledger, input, output, time, stop };
    // An error means that the client is gone or too slow. There is nobody to tell, and the
    // server goes on (S9, S16).
    let _client_is_gone = connection.talk().await;
}

struct Connection<'a, R, W> {
    ledger: &'a SharedEngine,
    input: BufReader<R>,
    output: BufWriter<W>,
    time: Duration,
    stop: watch::Receiver<bool>,
}

impl<R: AsyncRead + Unpin, W: AsyncWrite + Unpin> Connection<'_, R, W> {
    async fn talk(&mut self) -> io::Result<()> {
        let reason = self.answer_lines().await?;
        let time = self.time;
        let last_words = async {
            if let Some(reason) = reason {
                self.output.write_all(format!("error: {reason}\n").as_bytes()).await?;
            }
            self.output.shutdown().await
        };
        within(time, last_words).await?;
        // After an error the client may still be sending. If we closed with input that we did
        // not read, the system would reset the connection, and the client could lose its
        // answers (S10). The time is for all of it, so sending on forever keeps no place (S17).
        within(time, tokio::io::copy(&mut self.input, &mut tokio::io::sink())).await?;
        Ok(())
    }

    /// Answers line after line, until the input ends or the server stops. If the connection
    /// must close for another reason, this returns the reason for the client.
    async fn answer_lines(&mut self) -> io::Result<Option<String>> {
        let (mut reader, mut line, mut number) = (LineReader::default(), Vec::new(), 0_u64);
        loop {
            number += 1;
            // The next read would wait for the client, so the client gets its answers first (S3).
            if !self.input.buffer().contains(&b'\n') {
                within(self.time, self.output.flush()).await?;
            }
            line.clear();
            // The longest line and its `\n`. So a line that fills this without a `\n` is too long.
            let longest = u64::from(MAX_LINE) + 1;
            let mut input = (&mut self.input).take(longest);
            let read = input.read_until(b'\n', &mut line);
            tokio::select! {
                // The lines that are already here come before the stop (S18).
                biased;
                // The time is for the whole line, so single bytes do not help (S15).
                read = timeout(self.time, read) => {
                    let Ok(read) = read else { return Ok(Some(no_line(self.time))) };
                    read?;
                }
                () = stopped(&mut self.stop) => return Ok(None),
            }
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
            // The reader removes the mark of a first line itself, so it gets `text` as it is.
            if without_mark(number, text).trim_ascii() == b"balances" {
                // The time is for the whole report, and not for each write (S16).
                within(self.time, self.send_balances()).await?;
                continue;
            }
            match reader.read(number, text) {
                Err(error) => return Ok(Some(error.to_string())),
                Ok(Line::Blank | Line::Header) => {}
                Ok(Line::Row(row)) => {
                    let answer = match apply(self.ledger, row) {
                        Ok(()) => Cow::Borrowed("ok\n"),
                        Err(skipped) => Cow::Owned(format!("line {number}: {skipped}\n")),
                    };
                    within(self.time, self.output.write_all(answer.as_bytes())).await?;
                }
            }
        }
    }

    async fn send_balances(&mut self) -> io::Result<()> {
        // The copy is from one moment (S5). It lives until the client took the whole report.
        let accounts = self.ledger.balances();
        self.output.write_all(batch::BALANCES_HEADER.as_bytes()).await?;
        for (client, account) in &accounts {
            self.output.write_all(batch::balance_row(*client, account).as_bytes()).await?;
        }
        self.output.write_all(b"\n").await
    }
}

fn apply(ledger: &SharedEngine, row: Result<Transaction, BadRow>) -> Result<(), Skipped> {
    let transaction = row?;
    let skipped = Skipped::by_engine(&transaction);
    ledger.apply(transaction).map_err(skipped)
}

pub(super) fn no_line(time: Duration) -> String {
    format!("no complete line for {} seconds", time.as_secs())
}

/// An error if `step` takes longer. So the connection ends like one whose client is gone.
async fn within<T>(time: Duration, step: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    timeout(time, step).await.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

/// Done when the server stops. If nobody is left who could stop it, this waits forever.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stopping| *stopping).await.is_err() {
        pending::<()>().await;
    }
}
