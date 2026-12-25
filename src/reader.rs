use std::io::{Chain, Cursor, Read};
use std::str::{FromStr, Utf8Error, from_utf8};

use csv::{ByteRecord, Terminator};
use thiserror::Error;

use crate::engine::{ClaimStep, ClientId, ParseAmountError, Transaction, TxId};

mod lines;

pub use lines::{Line, LineReader, without_mark};

/// Why a row was skipped.
#[derive(Debug, Eq, Error, PartialEq)]
pub enum BadRow {
    #[error("text is not valid UTF-8")]
    Encoding,
    #[error("too few fields")]
    TooFewFields,
    #[error("value after the last column")]
    ExtraValue,
    #[error("unknown type")]
    Type,
    #[error("client is not a valid ID")]
    Client,
    #[error("tx is not a valid ID")]
    Tx,
    #[error("amount: {0}")]
    Amount(#[from] ParseAmountError),
}

/// Why the run must stop.
#[derive(Debug, Error)]
pub enum ReadError {
    #[error("cannot read the input: {0}")]
    Csv(#[from] csv::Error),
    #[error("header is not valid UTF-8")]
    HeaderEncoding,
    #[error("column `{0}` is missing")]
    MissingColumn(&'static str),
    #[error("column `{0}` appears twice")]
    RepeatedColumn(&'static str),
    #[error("line break inside a field, at or after line {0}")]
    LineBreak(u64),
}

pub struct Row {
    pub line: u64,
    pub result: Result<Transaction, BadRow>,
}

/// The first bytes, the rest of the input, and one more line end. `new` says why.
type WholeInput<R> = Chain<Chain<Cursor<Vec<u8>>, R>, &'static [u8]>;

pub struct TransactionReader<R> {
    csv: csv::Reader<WholeInput<R>>,
    record: ByteRecord,
    /// `None` if the file is empty or has only blank lines, and after an error.
    columns: Option<Columns>,
}

impl<R: Read> TransactionReader<R> {
    /// Reads and checks the header.
    pub fn new(mut input: R) -> Result<Self, ReadError> {
        // A pipe can return only a few bytes at first. If that is exactly the byte order mark, the
        // library takes the rest for an empty file, without an error. So its first read gets one
        // byte more than the mark.
        let mut start = Vec::new();
        input.by_ref().take(4).read_to_end(&mut start).map_err(csv::Error::from)?;
        // The `\n` at the end gives the last row a line end too, which `next_row` needs.
        let mut csv = csv_reader(Cursor::new(start).chain(input).chain(b"\n".as_slice()));
        let mut record = ByteRecord::new();
        let columns = match next_row(&mut csv, &mut record)? {
            Some(_) => Some(Columns::find(&record)?),
            None => None,
        };
        Ok(TransactionReader { csv, record, columns })
    }
}

impl<R: Read> Iterator for TransactionReader<R> {
    /// This error stops the run. A bad row is not an error here, but a `Row`.
    type Item = Result<Row, ReadError>;

    fn next(&mut self) -> Option<Self::Item> {
        let columns = self.columns.as_ref()?;
        match next_row(&mut self.csv, &mut self.record) {
            Ok(Some(line)) => Some(Ok(Row { line, result: columns.parse(&self.record) })),
            Ok(None) => None,
            Err(error) => {
                // The rows after this error can't be trusted, so the reader ends here.
                self.columns = None;
                Some(Err(error))
            }
        }
    }
}

/// We check the header and the number of fields ourselves, because our rules are different. Only
/// `\n` ends a row (D15).
fn csv_reader<R: Read>(input: R) -> csv::Reader<R> {
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .terminator(Terminator::Any(b'\n'))
        .from_reader(input)
}

/// Reads the next row that is not blank, and returns its line.
fn next_row<R: Read>(
    csv: &mut csv::Reader<R>,
    record: &mut ByteRecord,
) -> Result<Option<u64>, ReadError> {
    loop {
        let start = csv.position().line();
        match read_row(csv, record)? {
            RowRead::End => return Ok(None),
            RowRead::LineBreak => return Err(ReadError::LineBreak(start)),
            RowRead::Blank => {}
            // The reader is behind the `\n` of this row, so it is already on the next line.
            RowRead::Row => return Ok(Some(csv.position().line() - 1)),
        }
    }
}

enum RowRead {
    /// The input has no more rows.
    End,
    /// A field contains a line break (P11).
    LineBreak,
    Blank,
    Row,
}

/// Reads exactly one row into `record`.
fn read_row<R: Read>(
    csv: &mut csv::Reader<R>,
    record: &mut ByteRecord,
) -> Result<RowRead, csv::Error> {
    if !csv.read_byte_record(record)? {
        return Ok(RowRead::End);
    }
    // An open quote hides the rows after it, and the library does not report that.
    if has_line_break(record) {
        return Ok(RowRead::LineBreak);
    }
    let blank = record.len() == 1 && record.iter().all(|field| field.trim_ascii().is_empty());
    Ok(if blank { RowRead::Blank } else { RowRead::Row })
}

fn has_line_break(record: &ByteRecord) -> bool {
    record.iter().enumerate().any(|(index, field)| {
        // One `\r` at the very end of the row belongs to a Windows line end.
        let is_last = index + 1 == record.len();
        let field = if is_last { field.strip_suffix(b"\r").unwrap_or(field) } else { field };
        field.contains(&b'\n') || field.contains(&b'\r')
    })
}

/// Where the header puts each column.
struct Columns {
    kind: usize,
    client: usize,
    tx: usize,
    amount: usize,
    width: usize,
    /// How many fields a claim needs. It may leave out the amount if that is the last column.
    claim_width: usize,
}

impl Columns {
    fn find(header: &ByteRecord) -> Result<Self, ReadError> {
        let mut names = trimmed_fields(header).map_err(|_| ReadError::HeaderEncoding)?;
        while names.last().is_some_and(|name| name.is_empty()) {
            names.pop();
        }
        let position = |column: &'static str| {
            let mut found = names.iter().enumerate().filter(|(_, name)| **name == column);
            let (index, _) = found.next().ok_or(ReadError::MissingColumn(column))?;
            if found.next().is_some() {
                return Err(ReadError::RepeatedColumn(column));
            }
            Ok(index)
        };
        let kind = position("type")?;
        let client = position("client")?;
        let tx = position("tx")?;
        let amount = position("amount")?;
        let width = names.len();
        let claim_width = if amount + 1 == width { amount } else { width };
        Ok(Columns { kind, client, tx, amount, width, claim_width })
    }

    /// The order of the checks decides which fault we report.
    fn parse(&self, record: &ByteRecord) -> Result<Transaction, BadRow> {
        let fields = trimmed_fields(record).map_err(|_| BadRow::Encoding)?;
        // A missing field looks empty here. That is safe: without a type the row has too few fields,
        // and after that check only the amount of a claim can be missing, which we ignore.
        let field = |column: usize| fields.get(column).copied().unwrap_or_default();

        let kind = Kind::from_name(field(self.kind));
        let needed = if let Some(Kind::Claim(_)) = kind { self.claim_width } else { self.width };
        if fields.len() < needed {
            return Err(BadRow::TooFewFields);
        }
        if fields.iter().skip(self.width).any(|value| !value.is_empty()) {
            return Err(BadRow::ExtraValue);
        }

        let kind = kind.ok_or(BadRow::Type)?;
        let client = ClientId(parse_id(field(self.client)).ok_or(BadRow::Client)?);
        let tx = TxId(parse_id(field(self.tx)).ok_or(BadRow::Tx)?);
        let amount = field(self.amount);
        Ok(match kind {
            Kind::Deposit => Transaction::Deposit { client, tx, amount: amount.parse()? },
            Kind::Withdrawal => Transaction::Withdrawal { client, tx, amount: amount.parse()? },
            Kind::Claim(step) => Transaction::Claim { client, tx, step },
        })
    }
}

enum Kind {
    Deposit,
    Withdrawal,
    Claim(ClaimStep),
}

impl Kind {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "deposit" => Some(Kind::Deposit),
            "withdrawal" => Some(Kind::Withdrawal),
            "dispute" => Some(Kind::Claim(ClaimStep::Dispute)),
            "resolve" => Some(Kind::Claim(ClaimStep::Resolve)),
            "chargeback" => Some(Kind::Claim(ClaimStep::Chargeback)),
            _ => None,
        }
    }
}

fn trimmed_fields(record: &ByteRecord) -> Result<Vec<&str>, Utf8Error> {
    record.iter().map(|field| from_utf8(field.trim_ascii())).collect()
}

/// `parse` alone would accept a plus sign.
fn parse_id<T: FromStr>(text: &str) -> Option<T> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) { text.parse().ok() } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Parsed = Result<Transaction, BadRow>;

    /// Reads a whole file, with its header.
    fn read(file: impl AsRef<[u8]>) -> Vec<Parsed> {
        TransactionReader::new(file.as_ref()).unwrap().map(|row| row.unwrap().result).collect()
    }

    /// The line number of every row in a whole file.
    fn lines(file: &str) -> Vec<u64> {
        TransactionReader::new(file.as_bytes()).unwrap().map(|row| row.unwrap().line).collect()
    }

    /// The message that stops the run, from the header or from a row.
    fn stop_error(file: impl AsRef<[u8]>) -> Option<String> {
        let error = match TransactionReader::new(file.as_ref()) {
            Ok(mut rows) => rows.find_map(Result::err),
            Err(error) => Some(error),
        };
        error.map(|error| error.to_string())
    }

    fn line_break(line: u64) -> Option<String> {
        Some(format!("line break inside a field, at or after line {line}"))
    }

    /// Reads one row below the usual header.
    fn read_row(row: impl AsRef<[u8]>) -> Parsed {
        let mut rows = read([b"type,client,tx,amount\n", row.as_ref()].concat());
        assert_eq!(rows.len(), 1, "{:?}", String::from_utf8_lossy(row.as_ref()));
        rows.remove(0)
    }

    /// The message for a file that is refused because of its header.
    fn header_error(file: impl AsRef<[u8]>) -> Option<String> {
        TransactionReader::new(file.as_ref()).err().map(|error| error.to_string())
    }

    fn deposit(client: u16, tx: u32, amount: &str) -> Parsed {
        let amount = amount.parse().unwrap();
        Ok(Transaction::Deposit { client: ClientId(client), tx: TxId(tx), amount })
    }

    fn withdrawal(client: u16, tx: u32, amount: &str) -> Parsed {
        let amount = amount.parse().unwrap();
        Ok(Transaction::Withdrawal { client: ClientId(client), tx: TxId(tx), amount })
    }

    fn claim(client: u16, tx: u32, step: ClaimStep) -> Parsed {
        Ok(Transaction::Claim { client: ClientId(client), tx: TxId(tx), step })
    }

    #[test]
    fn p1_columns_in_any_order() {
        assert_eq!(read("amount,tx,client,type\n5,2,1,deposit\n"), [deposit(1, 2, "5")]);
    }

    #[test]
    fn p1_extra_column_is_ignored() {
        let file = "note,type,client,,tx,amount\nhello,deposit,1,x,2,5\n";
        assert_eq!(read(file), [deposit(1, 2, "5")]);
    }

    #[test]
    fn p1_blank_names_at_the_end_are_not_columns() {
        let file = "type,client,tx,amount, ,\ndeposit,1,2,5\ndispute,1,2\ndeposit,1,3,5,x\n";
        assert_eq!(
            read(file),
            [deposit(1, 2, "5"), claim(1, 2, ClaimStep::Dispute), Err(BadRow::ExtraValue)]
        );
    }

    #[test]
    fn p2_types_must_match_exactly() {
        assert_eq!(read_row("deposit,1,2,5"), deposit(1, 2, "5"));
        assert_eq!(read_row("withdrawal,1,2,5"), withdrawal(1, 2, "5"));
        assert_eq!(read_row("dispute,1,2,"), claim(1, 2, ClaimStep::Dispute));
        assert_eq!(read_row("resolve,1,2,"), claim(1, 2, ClaimStep::Resolve));
        assert_eq!(read_row("chargeback,1,2,"), claim(1, 2, ClaimStep::Chargeback));
        for kind in ["Deposit", "Withdrawal", "Dispute", "Resolve", "Chargeback", "deposits", ""] {
            for kind in [kind.to_string(), kind.to_uppercase()] {
                assert_eq!(read_row(format!("{kind},1,2,5")), Err(BadRow::Type), "{kind:?}");
            }
        }
    }

    #[test]
    fn p2_header_names_must_be_lowercase() {
        let error = header_error("Type,client,tx,amount\n");
        assert_eq!(error.as_deref(), Some("column `type` is missing"));
    }

    #[test]
    fn p3_ascii_whitespace_is_removed() {
        let file = " type,\tclient , tx, amount\n  deposit , 1,\t2 ,  5 \n";
        assert_eq!(read(file), [deposit(1, 2, "5")]);
    }

    #[test]
    fn p3_form_feed_is_removed_but_not_a_vertical_tab() {
        assert_eq!(read_row("deposit,1,2,\x0c5\x0c"), deposit(1, 2, "5"));
        let reason = ParseAmountError::UnexpectedCharacter('\x0b');
        assert_eq!(read_row("deposit,1,2,5\x0b"), Err(BadRow::Amount(reason)));
    }

    #[test]
    fn p3_unicode_space_is_part_of_the_value() {
        assert_eq!(read_row("deposit\u{a0},1,2,5"), Err(BadRow::Type));
        assert_eq!(read_row("deposit,\u{a0}1,2,5"), Err(BadRow::Client));
    }

    #[test]
    fn p3_other_spaces_are_part_of_a_header_name() {
        for name in ["type\u{a0}", "\u{a0}type", "type\x0b"] {
            let error = header_error(format!("{name},client,tx,amount\n"));
            assert_eq!(error.as_deref(), Some("column `type` is missing"), "{name:?}");
        }
    }

    #[test]
    fn p4_blank_lines_are_skipped() {
        for blank in ["", " \t ", "\" \"", "\"\""] {
            for end in ["\n", "\r\n"] {
                let file = format!("type,client,tx,amount{end}{blank}{end}deposit,1,2,5{end}");
                assert_eq!(read(&file), [deposit(1, 2, "5")], "{file:?}");
            }
        }
    }

    #[test]
    fn p4_blank_lines_before_the_header_are_skipped() {
        let file = "\n  \n\r\ntype,client,tx,amount\ndeposit,1,2,5\n";
        assert_eq!(read(file), [deposit(1, 2, "5")]);
    }

    #[test]
    fn p4_line_with_other_spaces_is_not_blank() {
        for line in ["\x0b", "\u{a0}"] {
            assert_eq!(read_row(line), Err(BadRow::TooFewFields), "{line:?}");
        }
    }

    #[test]
    fn p4_row_of_only_commas_is_a_bad_row() {
        assert_eq!(read_row(","), Err(BadRow::TooFewFields));
        assert_eq!(read_row(",,,"), Err(BadRow::Type));
    }

    #[test]
    fn p5_too_few_fields_is_a_bad_row() {
        for row in ["deposit,1,2", "withdrawal,1,2", "deposit", "dispute,1", "dispute"] {
            assert_eq!(read_row(row), Err(BadRow::TooFewFields), "{row:?}");
        }
    }

    #[test]
    fn p5_claim_may_leave_out_last_amount() {
        assert_eq!(read_row("dispute,1,2"), claim(1, 2, ClaimStep::Dispute));
        assert_eq!(read_row("resolve,1,2"), claim(1, 2, ClaimStep::Resolve));
        assert_eq!(read_row("chargeback,1,2"), claim(1, 2, ClaimStep::Chargeback));
    }

    #[test]
    fn p5_claim_needs_amount_field_when_not_last() {
        let file = "type,client,tx,amount,note\ndispute,1,2\ndispute,1,2,\ndispute,1,2,,\n";
        let too_few = || Err(BadRow::TooFewFields);
        assert_eq!(read(file), [too_few(), too_few(), claim(1, 2, ClaimStep::Dispute)]);
    }

    #[test]
    fn p6_extra_value_is_a_bad_row() {
        assert_eq!(read_row("deposit,1,2,1,000.50"), Err(BadRow::ExtraValue));
        assert_eq!(read_row("dispute,1,2,,x"), Err(BadRow::ExtraValue));
    }

    #[test]
    fn p6_blank_extra_field_is_fine() {
        assert_eq!(read_row("deposit,1,2,5,"), deposit(1, 2, "5"));
        assert_eq!(read_row("deposit,1,2,5, ,"), deposit(1, 2, "5"));
    }

    #[test]
    fn p7_amount_of_claim_is_ignored() {
        for amount in ["5", "-1", "abc"] {
            assert_eq!(read_row(format!("dispute,1,2,{amount}")), claim(1, 2, ClaimStep::Dispute));
        }
    }

    #[test]
    fn p8_valid_ids() {
        assert_eq!(read_row("deposit,007,0002,5"), deposit(7, 2, "5"));
        assert_eq!(read_row("deposit,0,0,5"), deposit(0, 0, "5"));
        assert_eq!(read_row("deposit,65535,4294967295,5"), deposit(u16::MAX, u32::MAX, "5"));
        assert_eq!(read_row("deposit,1,70000,5"), deposit(1, 70_000, "5"));
    }

    #[test]
    fn p8_bad_ids() {
        for id in ["+1", "-1", "0x10", "1.0", "", "1 0", "٣", "65536", "70000"] {
            assert_eq!(read_row(format!("deposit,{id},2,5")), Err(BadRow::Client), "{id:?}");
        }
        for id in ["+1", "-1", "0x10", "1.0", "", "1 0", "٣", "4294967296"] {
            assert_eq!(read_row(format!("deposit,1,{id},5")), Err(BadRow::Tx), "{id:?}");
        }
    }

    #[test]
    fn p10_invalid_utf8_in_any_column_is_a_bad_row() {
        let file = b"type,client,tx,amount,note\n\
            deposit,1,2,5,\xff\n\
            deposit,1,2,\xff,\n\
            dispute,1,2,\xff,\n\
            deposit,1,2,5,,\xff\n\
            deposit,1,2,5,\n";
        let bad = || Err(BadRow::Encoding);
        assert_eq!(read(file), [bad(), bad(), bad(), bad(), deposit(1, 2, "5")]);
    }

    #[test]
    fn p10_line_with_only_invalid_utf8_is_not_blank() {
        assert_eq!(read_row(b"\xff"), Err(BadRow::Encoding));
    }

    #[test]
    fn p11_line_break_in_a_field_stops() {
        for column in 0..5 {
            for value in ["\"a\nb\"", "\"a\rb\"", "a\rb"] {
                let mut fields = ["deposit", "1", "2", "5", ""];
                fields[column] = value;
                let file = format!("type,client,tx,amount\n{}\n", fields.join(","));
                assert_eq!(stop_error(&file), line_break(2), "{file:?}");
            }
        }
    }

    #[test]
    fn p11_open_quote_stops() {
        let header = "type,client,tx,amount\n";
        let file = format!("{header}deposit,1,1,5\ndeposit,1,2,\"5\ndeposit,1,3,5\n");
        assert_eq!(stop_error(file), line_break(3));
        // The empty line comes first, so the message names that one.
        let file = format!("{header}\ndeposit,1,2,\"5\ndeposit,1,3,5\n");
        assert_eq!(stop_error(file), line_break(2));
    }

    #[test]
    fn e3_reader_ends_after_a_stop_error() {
        let file = "type,client,tx,amount\ndeposit,1,1,\"5\n\"\ndeposit,1,2,5\n";
        let mut rows = TransactionReader::new(file.as_bytes()).unwrap();
        assert!(matches!(rows.next(), Some(Err(ReadError::LineBreak(2)))));
        // The row after the error looks fine, but its line can no longer be trusted.
        assert!(rows.next().is_none());
    }

    #[test]
    fn p11_open_quote_in_last_row_stops() {
        assert_eq!(stop_error("type,client,tx,amount\ndeposit,1,2,\"5"), line_break(2));
    }

    #[test]
    fn p11_line_break_in_the_header_stops() {
        assert_eq!(stop_error("\ntype,client,tx,\"amount\n\"\n"), line_break(1));
    }

    #[test]
    fn p11_file_with_only_cr_is_refused() {
        assert_eq!(stop_error("type,client,tx,amount\rdeposit,1,2,5\r"), line_break(1));
    }

    #[test]
    fn p11_only_the_last_field_may_end_with_cr() {
        let file = "type,client,tx,amount\r\ndeposit,1,2,5\r\ndeposit,1,3,5\r,\r\n";
        assert_eq!(stop_error(file), line_break(3));
        assert_eq!(stop_error("type,client,tx,amount\ndeposit,1,2,5\r\r\n"), line_break(2));
    }

    #[test]
    fn p11_is_checked_before_the_encoding() {
        let file = b"type,client,tx,amount\ndeposit,1,\xff,\"5\n\"\n";
        assert_eq!(stop_error(file), line_break(2));
    }

    #[test]
    fn p11_is_checked_before_blank_rows() {
        for row in ["\r\r\n", "\"\n\"\n"] {
            assert_eq!(stop_error(format!("type,client,tx,amount\n{row}")), line_break(2));
        }
    }

    #[test]
    fn p12_quoted_value_is_read() {
        let file = "\"type\",\"client\",\"tx\",\"amount\"\n\"deposit\",\"1\",\"2\",\"5\"\n";
        assert_eq!(read(file), [deposit(1, 2, "5")]);
    }

    #[test]
    fn p12_quote_after_space_is_part_of_the_value() {
        let reason = ParseAmountError::UnexpectedCharacter('"');
        assert_eq!(read_row("deposit,1,2, \"5\""), Err(BadRow::Amount(reason)));
    }

    #[test]
    fn p13_blank_lines_and_header_count() {
        let file = "\ntype,client,tx,amount\n\n\ndeposit,1,1,5\n  \ndeposit,1,2,5\n";
        assert_eq!(lines(file), [5, 7]);
    }

    #[test]
    fn p13_windows_line_ends_count_once() {
        let file = "type,client,tx,amount\r\n\r\ndeposit,1,1,5\r\ndeposit,1,2,5\r\n";
        assert_eq!(lines(file), [3, 4]);
    }

    #[test]
    fn p13_last_line_needs_no_line_end() {
        assert_eq!(lines("type,client,tx,amount\ndeposit,1,1,5\n\ndeposit,1,2,5"), [2, 4]);
    }

    #[test]
    fn p13_bad_rows_have_a_line() {
        assert_eq!(lines("type,client,tx,amount\nx\n\ndeposit,1,1,x\n"), [2, 4]);
    }

    #[test]
    fn p14_byte_order_mark_is_ignored() {
        let file = "\u{feff}type,client,tx,amount\ndeposit,1,2,5\n";
        assert_eq!(read(file), [deposit(1, 2, "5")]);
    }

    /// Returns only a few bytes for each read, like a slow pipe.
    struct SmallReads<'a> {
        file: &'a [u8],
        size: usize,
    }

    impl Read for SmallReads<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let size = self.size.min(buffer.len());
            self.file.read(&mut buffer[..size])
        }
    }

    #[test]
    fn p14_byte_order_mark_is_ignored_in_small_reads() {
        let file = "\u{feff}type,client,tx,amount\ndeposit,1,2,5\n";
        for size in 1..=8 {
            let input = SmallReads { file: file.as_bytes(), size };
            let rows = TransactionReader::new(input).map_err(|error| error.to_string());
            let rows: Vec<_> = rows.unwrap().map(|row| row.unwrap()).collect();
            assert_eq!(rows.len(), 1, "{size} bytes for each read");
            assert_eq!((rows[0].line, &rows[0].result), (2, &deposit(1, 2, "5")));
        }
    }

    #[test]
    fn p14_only_one_byte_order_mark_is_ignored() {
        let error = header_error("\u{feff}\u{feff}type,client,tx,amount\n");
        assert_eq!(error.as_deref(), Some("column `type` is missing"));
        assert_eq!(read("\u{feff}"), []);
    }

    #[test]
    fn e3_missing_column_stops() {
        for (header, missing) in [
            ("client,tx,amount", "type"),
            ("type,tx,amount", "client"),
            ("type,client,amount", "tx"),
            ("type,client,tx", "amount"),
        ] {
            assert_eq!(header_error(header), Some(format!("column `{missing}` is missing")));
        }
    }

    #[test]
    fn e3_repeated_column_stops() {
        let error = header_error("type,client,tx,amount,amount\n");
        assert_eq!(error.as_deref(), Some("column `amount` appears twice"));
    }

    #[test]
    fn e3_invalid_utf8_in_header_stops() {
        let error = header_error(b"type,client,tx,amount,\xff\n");
        assert_eq!(error.as_deref(), Some("header is not valid UTF-8"));
    }

    #[test]
    fn e6_empty_file_has_no_rows() {
        assert_eq!(read(""), []);
    }

    #[test]
    fn e6_file_with_only_blank_lines_has_no_rows() {
        assert_eq!(read("\n  \n\r\n"), []);
    }

    #[test]
    fn bad_row_reports_first_fault() {
        let amount = BadRow::Amount(ParseAmountError::UnexpectedCharacter('x'));
        let cases: [(&[u8], BadRow); 7] = [
            (b"Deposit,x,x,x,\xff", BadRow::Encoding),
            (b"Deposit,x,x,x,x", BadRow::ExtraValue),
            (b"Deposit,x,x", BadRow::TooFewFields),
            (b"Deposit,x,x,x", BadRow::Type),
            (b"deposit,x,x,x", BadRow::Client),
            (b"deposit,1,x,x", BadRow::Tx),
            (b"deposit,1,2,x", amount),
        ];
        for (row, fault) in cases {
            assert_eq!(read_row(row), Err(fault));
        }
    }

    #[test]
    fn e1_amount_fault_names_the_reason() {
        let fault = read_row("deposit,1,2,1e2").unwrap_err();
        assert_eq!(fault.to_string(), "amount: unexpected character 'e'");
    }
}
