use std::io::{self, BufWriter, Read, Write};

use thiserror::Error;

use crate::engine::{Account, ClientId, Engine, Rejection, Transaction};
use crate::reader::{BadRow, ReadError, Row, TransactionReader};

#[derive(Debug, Error)]
pub enum BatchError {
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("cannot write the balances: {0}")]
    Output(io::Error),
    #[error("some skipped rows were not reported: {0}")]
    Reports(io::Error),
}

/// Applies every row of the input, and then writes the balances to `output`. Each skipped row gets
/// one line in `reports`.
pub fn run(
    input: impl Read,
    output: impl Write,
    mut reports: impl Write,
) -> Result<(), BatchError> {
    let mut engine = Engine::default();
    let mut reported = Ok(());
    for row in TransactionReader::new(input)? {
        let Row { line, result } = row?;
        if let Err(skipped) = apply(&mut engine, result) {
            // Written at once and as a whole line, so that nothing is lost if the run stops.
            let written = reports.write_all(format!("line {line}: {skipped}\n").as_bytes());
            reported = reported.and(written);
        }
    }
    // A caller may pass a buffered writer, and an error in its last part would be lost.
    reported = reported.and(reports.flush());
    write_balances(&engine, output).map_err(BatchError::Output)?;
    reported.map_err(BatchError::Reports)
}

/// Why a row changed no balance.
#[derive(Debug, Error)]
pub(crate) enum Skipped {
    #[error("bad row: {0}")]
    BadRow(#[from] BadRow),
    #[error("refused: {0}")]
    Refused(Rejection),
    #[error("ignored: {0}")]
    Ignored(Rejection),
}

impl Skipped {
    /// What it is called when the engine does not apply this row.
    pub(crate) fn by_engine(transaction: &Transaction) -> fn(Rejection) -> Skipped {
        match transaction {
            Transaction::Deposit { .. } | Transaction::Withdrawal { .. } => Skipped::Refused,
            Transaction::Claim { .. } => Skipped::Ignored,
        }
    }
}

fn apply(engine: &mut Engine, row: Result<Transaction, BadRow>) -> Result<(), Skipped> {
    let transaction = row?;
    let skipped = Skipped::by_engine(&transaction);
    engine.apply(transaction).map_err(skipped)
}

pub(crate) const BALANCES_HEADER: &str = "client,available,held,total,locked\n";

/// One line of the balances, with its `\n` (I8).
pub(crate) fn balance_row(ClientId(client): ClientId, account: &Account) -> String {
    let (available, held, total) = (account.available(), account.held(), account.total());
    format!("{client},{available},{held},{total},{}\n", account.is_locked())
}

fn write_balances(engine: &Engine, output: impl Write) -> io::Result<()> {
    let mut output = BufWriter::new(output);
    output.write_all(BALANCES_HEADER.as_bytes())?;
    for (client, account) in engine.accounts() {
        output.write_all(balance_row(client, account).as_bytes())?;
    }
    // Without this, an error in the last part would be lost.
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "client,available,held,total,locked\n";

    /// One accepted deposit, and two rows that are skipped.
    const TWO_SKIPPED: &str = "type,client,tx,amount\n\
        deposit,1,1,5\n\
        withdrawal,1,2,9\n\
        resolve,1,1\n";
    const TWO_SKIPPED_BALANCES: &str =
        "client,available,held,total,locked\n1,5.0000,0.0000,5.0000,false\n";

    /// Keeps what is written. The first writes, or every flush, can fail.
    #[derive(Default)]
    struct TestWriter {
        written: Vec<u8>,
        failing_writes: usize,
        flush_fails: bool,
    }

    impl TestWriter {
        fn text(&self) -> &str {
            std::str::from_utf8(&self.written).unwrap()
        }
    }

    impl Write for TestWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.failing_writes > 0 {
                self.failing_writes -= 1;
                return Err(io::Error::other("no space"));
            }
            self.written.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            if self.flush_fails { Err(io::Error::other("no space")) } else { Ok(()) }
        }
    }

    struct BrokenInput;

    impl Read for BrokenInput {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("disk is gone"))
        }
    }

    /// Runs a file, and returns the output, the reports and the message of the error.
    fn run_file(file: impl Read) -> (String, String, Option<String>) {
        let (mut output, mut reports) = (TestWriter::default(), TestWriter::default());
        let error = message(run(file, &mut output, &mut reports));
        (output.text().to_string(), reports.text().to_string(), error)
    }

    fn message(result: Result<(), BatchError>) -> Option<String> {
        result.err().map(|error| error.to_string())
    }

    #[test]
    fn e1_skipped_rows_are_reported_with_line_and_reason() {
        let file = "type,client,tx,amount\n\
            deposit,1,1,5\n\
            withdrawal,1,2,9\n\
            \n\
            deposit,1,1,5\n\
            resolve,1,1\n\
            Deposit,1,3,5\n\
            deposit,1,4,1e2\n\
            deposit,1,5,2\n";
        let (output, reports, error) = run_file(file.as_bytes());
        assert_eq!(
            reports,
            "line 3: refused: not enough available funds\n\
             line 5: refused: transaction ID was already used\n\
             line 6: ignored: deposit is not disputed\n\
             line 7: bad row: unknown type\n\
             line 8: bad row: amount: unexpected character 'e'\n"
        );
        assert_eq!(output, format!("{HEADER}1,7.0000,0.0000,7.0000,false\n"));
        assert_eq!(error, None);
    }

    /// Not in the samples, because a file with invalid bytes is hard to read and edit.
    #[test]
    fn e1_invalid_utf8_is_reported() {
        let (_, reports, _) = run_file(b"type,client,tx,amount\ndeposit,1,1,\xff\n".as_slice());
        assert_eq!(reports, "line 2: bad row: text is not valid UTF-8\n");
    }

    #[test]
    fn e1_valid_file_has_no_reports() {
        let (_, reports, error) = run_file("type,client,tx,amount\ndeposit,1,1,5\n".as_bytes());
        assert_eq!((reports.as_str(), error), ("", None));
    }

    #[test]
    fn e2_read_error_in_the_middle_prints_no_balances() {
        let (output, reports, error) = run_file(TWO_SKIPPED.as_bytes().chain(BrokenInput));
        assert_eq!(output, "");
        assert_eq!(reports.lines().count(), 2);
        assert_eq!(error.as_deref(), Some("cannot read the input: disk is gone"));
    }

    #[test]
    fn e3_line_break_prints_no_balances() {
        let file = "type,client,tx,amount\ndeposit,1,1,5\ndeposit,1,2,\"5\n";
        let (output, _, error) = run_file(file.as_bytes());
        assert_eq!(output, "");
        assert_eq!(error.as_deref(), Some("line break inside a field, at or after line 3"));
    }

    #[test]
    fn e3_wrong_header_prints_no_balances() {
        let (output, _, error) = run_file("type,client,tx\ndispute,1,1\n".as_bytes());
        assert_eq!(output, "");
        assert_eq!(error.as_deref(), Some("column `amount` is missing"));
    }

    #[test]
    fn e5_failed_output_is_an_error() {
        let output = TestWriter { failing_writes: usize::MAX, ..Default::default() };
        let error = message(run(TWO_SKIPPED.as_bytes(), output, io::sink()));
        assert_eq!(error.as_deref(), Some("cannot write the balances: no space"));
    }

    #[test]
    fn e5_failed_flush_is_an_error() {
        let output = TestWriter { flush_fails: true, ..Default::default() };
        let error = message(run(TWO_SKIPPED.as_bytes(), output, io::sink()));
        assert_eq!(error.as_deref(), Some("cannot write the balances: no space"));
    }

    #[test]
    fn e6_empty_file_prints_only_the_header() {
        for file in ["", "\n  \n", "type,client,tx,amount\n"] {
            let expected = (HEADER.to_string(), String::new(), None);
            assert_eq!(run_file(file.as_bytes()), expected, "{file:?}");
        }
    }

    #[test]
    fn e7_lost_report_still_prints_balances() {
        let mut output = TestWriter::default();
        let reports = TestWriter { failing_writes: usize::MAX, ..Default::default() };
        let error = message(run(TWO_SKIPPED.as_bytes(), &mut output, reports));
        assert_eq!(output.text(), TWO_SKIPPED_BALANCES);
        assert_eq!(error.as_deref(), Some("some skipped rows were not reported: no space"));
    }

    #[test]
    fn e7_failed_flush_is_an_error() {
        let mut output = TestWriter::default();
        let reports = TestWriter { flush_fails: true, ..Default::default() };
        let error = message(run(TWO_SKIPPED.as_bytes(), &mut output, reports));
        assert_eq!(output.text(), TWO_SKIPPED_BALANCES);
        assert_eq!(error.as_deref(), Some("some skipped rows were not reported: no space"));
    }

    #[test]
    fn e7_later_reports_are_still_written() {
        let mut reports = TestWriter { failing_writes: 1, ..Default::default() };
        let error = message(run(TWO_SKIPPED.as_bytes(), io::sink(), &mut reports));
        assert_eq!(reports.text(), "line 4: ignored: deposit is not disputed\n");
        assert_eq!(error.as_deref(), Some("some skipped rows were not reported: no space"));
    }

    #[test]
    fn e7_input_or_output_error_is_reported_first() {
        let broken = || TestWriter { failing_writes: usize::MAX, ..Default::default() };
        let error = message(run(TWO_SKIPPED.as_bytes(), broken(), broken()));
        assert_eq!(error.as_deref(), Some("cannot write the balances: no space"));

        let input = TWO_SKIPPED.as_bytes().chain(BrokenInput);
        let error = message(run(input, io::sink(), broken()));
        assert_eq!(error.as_deref(), Some("cannot read the input: disk is gone"));
    }

    #[test]
    fn i7_header_and_clients_in_order() {
        let file = "type,client,tx,amount\ndeposit,10,1,1\ndeposit,2,2,1\ndeposit,1,3,1\n";
        let (output, ..) = run_file(file.as_bytes());
        let first_fields: Vec<_> = output.lines().map(|l| l.split(',').next().unwrap()).collect();
        assert_eq!(first_fields, ["client", "1", "2", "10"]);
        assert!(output.starts_with(HEADER));
    }

    #[test]
    fn i8_row_format() {
        let file = "type,client,tx,amount\n\
            deposit,1,1,100\n\
            withdrawal,1,2,80\n\
            dispute,1,1\n\
            deposit,2,3,1.5\n\
            deposit,2,4,2\n\
            dispute,2,4\n\
            chargeback,2,4\n";
        let (output, ..) = run_file(file.as_bytes());
        let rows = "1,-80.0000,100.0000,20.0000,false\n2,1.5000,0.0000,1.5000,true\n";
        assert_eq!(output, format!("{HEADER}{rows}"));
    }
}
