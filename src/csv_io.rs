use std::io::Read;
use std::str::{FromStr, Utf8Error, from_utf8};

use csv::ByteRecord;
use thiserror::Error;

use crate::engine::{ClaimStep, ClientId, ParseAmountError, Transaction, TxId};

/// Why a row was skipped.
#[derive(Debug, Error, PartialEq)]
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
}

pub struct TransactionReader<R> {
    csv: csv::Reader<R>,
    record: ByteRecord,
    /// `None` if the file is empty.
    columns: Option<Columns>,
}

impl<R: Read> TransactionReader<R> {
    /// Reads and checks the header.
    pub fn new(input: R) -> Result<Self, ReadError> {
        // We check the header and the number of fields ourselves, because our rules are different.
        let mut csv =
            csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(input);
        let mut record = ByteRecord::new();
        let columns =
            if csv.read_byte_record(&mut record)? { Some(Columns::find(&record)?) } else { None };
        Ok(TransactionReader { csv, record, columns })
    }
}

impl<R: Read> Iterator for TransactionReader<R> {
    /// The outer error stops the run, the inner one skips the row.
    type Item = Result<Result<Transaction, BadRow>, ReadError>;

    fn next(&mut self) -> Option<Self::Item> {
        let columns = self.columns.as_ref()?;
        match self.csv.read_byte_record(&mut self.record) {
            Ok(true) => Some(Ok(columns.parse(&self.record))),
            Ok(false) => None,
            Err(error) => Some(Err(error.into())),
        }
    }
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

    type Row = Result<Transaction, BadRow>;

    /// Reads a whole file, with its header.
    fn read(file: impl AsRef<[u8]>) -> Vec<Row> {
        TransactionReader::new(file.as_ref()).unwrap().map(Result::unwrap).collect()
    }

    /// Reads one row below the usual header.
    fn read_row(row: impl AsRef<[u8]>) -> Row {
        let mut rows = read([b"type,client,tx,amount\n", row.as_ref()].concat());
        assert_eq!(rows.len(), 1, "{:?}", String::from_utf8_lossy(row.as_ref()));
        rows.remove(0)
    }

    /// The message for a file that is refused because of its header.
    fn header_error(file: impl AsRef<[u8]>) -> Option<String> {
        TransactionReader::new(file.as_ref()).err().map(|error| error.to_string())
    }

    fn deposit(client: u16, tx: u32, amount: &str) -> Row {
        let amount = amount.parse().unwrap();
        Ok(Transaction::Deposit { client: ClientId(client), tx: TxId(tx), amount })
    }

    fn withdrawal(client: u16, tx: u32, amount: &str) -> Row {
        let amount = amount.parse().unwrap();
        Ok(Transaction::Withdrawal { client: ClientId(client), tx: TxId(tx), amount })
    }

    fn claim(client: u16, tx: u32, step: ClaimStep) -> Row {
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
        for kind in ["Deposit", "DEPOSIT", "deposits", ""] {
            assert_eq!(read_row(format!("{kind},1,2,5")), Err(BadRow::Type), "{kind:?}");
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
    fn p3_unicode_space_is_part_of_the_value() {
        assert_eq!(read_row("deposit\u{a0},1,2,5"), Err(BadRow::Type));
        assert_eq!(read_row("deposit,\u{a0}1,2,5"), Err(BadRow::Client));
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
    fn p14_byte_order_mark_is_ignored() {
        let file = "\u{feff}type,client,tx,amount\ndeposit,1,2,5\n";
        assert_eq!(read(file), [deposit(1, 2, "5")]);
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
