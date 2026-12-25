use std::collections::VecDeque;
use std::mem;

use csv::ByteRecord;

use super::{BadRow, Columns, ReadError, RowRead, csv_reader, read_row};
use crate::engine::Transaction;

/// What one line was.
pub enum Line {
    /// Skipped without a report (P4).
    Blank,
    /// The first line that is not blank (P1).
    Header,
    Row(Result<Transaction, BadRow>),
}

/// Reads a stream one line at a time, with the rules of `TransactionReader`.
pub struct LineReader {
    /// Gets one line at a time. The library stops for good at the end of its input, so every
    /// line that goes in must end a row.
    csv: csv::Reader<VecDeque<u8>>,
    record: ByteRecord,
    /// `None` until the header was read.
    columns: Option<Columns>,
    started: bool,
}

impl Default for LineReader {
    fn default() -> Self {
        // The library removes a byte order mark from the first bytes it gets, also if they are
        // not the start of the stream. After this row it removes none, and `read` decides (P14).
        let mut csv = csv_reader(VecDeque::from(*b"-\n"));
        let mut record = ByteRecord::new();
        csv.read_byte_record(&mut record).expect("a row in memory can be read");
        LineReader { csv, record, columns: None, started: false }
    }
}

impl LineReader {
    /// `line` is one complete line without its `\n`. `number` is only used in the error. After
    /// an error, the stream must not be read further.
    pub fn read(&mut self, number: u64, line: &[u8]) -> Result<Line, ReadError> {
        let is_first = !mem::replace(&mut self.started, true);
        let mark = if is_first { line.strip_prefix(b"\xef\xbb\xbf".as_slice()) } else { None };
        let line = mark.unwrap_or(line);
        // The library skips an empty line and waits for the next one, which is not there yet.
        if line.is_empty() {
            return Ok(Line::Blank);
        }
        let input = self.csv.get_mut();
        input.extend(line);
        input.push_back(b'\n');
        match read_row(&mut self.csv, &mut self.record)? {
            RowRead::Blank => Ok(Line::Blank),
            // An open quote takes the `\n` into the field, and the library then ends its input.
            // It also ends it if a line gives no row at all, and then we must not go on either.
            RowRead::LineBreak | RowRead::End => Err(ReadError::LineBreak(number)),
            RowRead::Row => match &self.columns {
                Some(columns) => Ok(Line::Row(columns.parse(&self.record))),
                None => {
                    self.columns = Some(Columns::find(&self.record)?);
                    Ok(Line::Header)
                }
            },
        }
    }
}
