//! Random amounts and random files.

use payments_engine::batch::{self, BatchError};
use payments_engine::engine::{Amount, ParseAmountError, Transaction};
use payments_engine::reader::{BadRow, Line, LineReader, Row, TransactionReader};
use proptest::prelude::*;
use proptest::sample::select;

/// The largest Amount, in ten-thousandths.
const MAX_AMOUNT: u128 = 18_446_744_073_709_551_615;

/// How the program prints a number of ten-thousandths.
fn printed(units: u128) -> String {
    format!("{}.{:04}", units / 10_000, units % 10_000)
}

/// Removes the zeros that do not change the value, so that `007.10` and `7.1000` are the same.
fn without_extra_zeros(amount: &str) -> (&str, &str) {
    let (whole, decimals) = amount.split_once('.').unwrap_or((amount, ""));
    (whole.trim_start_matches('0'), decimals.trim_end_matches('0'))
}

proptest! {
    #[test]
    fn p9_every_way_to_write_an_amount_is_read(
        units in prop_oneof![
            0..=100_000_u128,
            0..=MAX_AMOUNT,
            MAX_AMOUNT - 20..=MAX_AMOUNT + 20,
            MAX_AMOUNT..=u128::MAX / 100,
        ],
        zeros_in_front in 0..30_usize,
        zeros_behind in 0..30_usize,
        shorten in any::<bool>(),
        drop_dot in any::<bool>(),
    ) {
        let long = format!(
            "{}{}{}", "0".repeat(zeros_in_front), printed(units), "0".repeat(zeros_behind),
        );
        let short = long.trim_matches('0');
        let text = match (shorten, drop_dot) {
            (false, _) => long.as_str(),
            (true, _) if units == 0 => "0",
            (true, false) => short,
            (true, true) => short.trim_end_matches('.'),
        };
        let expected =
            if units <= MAX_AMOUNT { Ok(printed(units)) } else { Err(ParseAmountError::TooLarge) };
        prop_assert_eq!(text.parse::<Amount>().map(|a| a.to_string()), expected, "{}", text);
    }

    #[test]
    fn p9_odd_amount_is_refused_or_kept(
        text in "[-+0-9]{0,2}[0-9]{0,7}([.]|[.]{0,2})[0-9]{0,6}[0-9.eE_ ٣]?",
    ) {
        if let Ok(amount) = text.parse::<Amount>() {
            let printed = amount.to_string();
            prop_assert_eq!(without_extra_zeros(&text), without_extra_zeros(&printed));
        }
    }

    #[test]
    fn i8_random_balances_have_four_decimals(
        // Small ones too, because the sign is easy to lose when the whole part is 0.
        units in prop_oneof![0..=20_000_u64, 0..=i64::MAX.unsigned_abs()],
    ) {
        let amount = printed(units.into());
        let file = format!(
            "type,client,tx,amount\n\
             deposit,1,1,{amount}\n\
             deposit,2,2,{amount}\n\
             withdrawal,2,3,{amount}\n\
             dispute,2,2\n"
        );
        let mut output = Vec::new();
        prop_assert!(batch::run(file.as_bytes(), &mut output, Vec::new()).is_ok());
        let minus = if units == 0 { "" } else { "-" };
        let expected = format!(
            "client,available,held,total,locked\n\
             1,{amount},0.0000,{amount},false\n\
             2,{minus}{amount},{amount},0.0000,false\n"
        );
        prop_assert_eq!(String::from_utf8(output).unwrap(), expected);
    }
}

type Bytes = &'static [u8];

const TYPES: &[Bytes] =
    &[b"deposit", b"withdrawal", b"dispute", b"resolve", b"chargeback", b" deposit\t", b"Deposit"];
const IDS: &[Bytes] = &[b"1", b"2", b"3", b" 1 ", b"\"2\"", b"003", b"-1", b"99999999999"];
const AMOUNTS: &[Bytes] = &[b"5", b"0.0001", b"", b"\"7.5\"", b"1e2", b"922337203685477.5807"];
const ENDS: &[Bytes] = &[b"\n", b"\n", b"\n", b"\r\n", b"\n\n", b"\n \t\n", b"\n\" \"\n", b",\n"];
/// Can appear in place of any other piece.
const ODD: &[Bytes] =
    &[b"\"", b"\"\"", b",", b"\r", b"\n", b" ", b"x", b"\xff", b"\xc2\xa0", b"\xef\xbb\xbf", b"\0"];

fn piece(usual: &'static [Bytes]) -> impl Strategy<Value = Bytes> {
    prop_oneof![40 => select(usual), 1 => select(ODD)]
}

/// A valid header, and rows of which some are odd. With only random bytes, almost no file would
/// get past the header.
fn odd_rows() -> impl Strategy<Value = Vec<u8>> {
    let comma: Bytes = b",";
    let row = (piece(TYPES), piece(IDS), piece(IDS), piece(AMOUNTS), piece(ENDS));
    let row = row.prop_map(move |(kind, client, tx, amount, end)| {
        [kind, comma, client, comma, tx, comma, amount, end].concat()
    });
    prop::collection::vec(row, 0..30)
        .prop_map(|rows| [b"type,client,tx,amount\n".to_vec(), rows.concat()].concat())
}

fn odd_file() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![1 => prop::collection::vec(any::<u8>(), 0..300), 4 => odd_rows()]
}

proptest! {
    #[test]
    fn odd_files_never_panic(file in odd_file()) {
        let mut output = Vec::new();
        match batch::run(file.as_slice(), &mut output, Vec::new()) {
            Ok(()) => prop_assert!(output.starts_with(b"client,available,held,total,locked\n")),
            Err(BatchError::Read(_)) => prop_assert!(output.is_empty()),
            Err(error @ (BatchError::Output(_) | BatchError::Reports(_))) => {
                prop_assert!(false, "a Vec can always be written: {}", error);
            }
        }
    }

    #[test]
    fn p11_no_row_disappears(file in odd_rows()) {
        let rows: Result<Vec<_>, _> = TransactionReader::new(file.as_slice()).unwrap().collect();
        // After an error the run stops with a message, so nothing is hidden.
        if let Ok(rows) = rows {
            let found: Vec<u64> = rows.iter().map(|row| row.line).collect();
            prop_assert!(found.is_sorted_by(|a, b| a < b), "{:?}", found);
            for (line, text) in (1..).zip(file.split(|byte| *byte == b'\n')) {
                let is_blank = text.iter().all(|byte| byte.is_ascii_whitespace() || *byte == b'"');
                let is_header = line == 1;
                prop_assert!(is_blank || is_header || found.contains(&line), "line {}", line);
            }
        }
    }

    #[test]
    fn line_reader_reads_like_the_file_reader(file in odd_file()) {
        let (file_rows, file_stop) = through_file_reader(&file);
        let (line_rows, line_stop) = through_line_reader(&file);
        prop_assert_eq!(line_rows, file_rows);
        // After empty lines, the file reader names the first of them for a line break, and the
        // line reader the line itself.
        let line_break = |stop: &Option<String>| {
            let number = stop.as_ref()?.strip_prefix(LINE_BREAK)?.parse::<u64>().ok();
            Some(number.expect("the message ends with the line"))
        };
        match (line_break(&file_stop), line_break(&line_stop)) {
            (Some(file_line), Some(line)) => prop_assert!(file_line <= line),
            (None, None) | (Some(_), None) | (None, Some(_)) => {
                prop_assert_eq!(line_stop, file_stop);
            }
        }
    }
}

const LINE_BREAK: &str = "line break inside a field, at or after line ";

/// Every row with its line, and the message if the reader stopped.
type Read = (Vec<(u64, Result<Transaction, BadRow>)>, Option<String>);

fn through_file_reader(file: &[u8]) -> Read {
    let mut rows = Vec::new();
    let reader = match TransactionReader::new(file) {
        Ok(reader) => reader,
        Err(error) => return (rows, Some(error.to_string())),
    };
    for row in reader {
        match row {
            Ok(Row { line, result }) => rows.push((line, result)),
            Err(error) => return (rows, Some(error.to_string())),
        }
    }
    (rows, None)
}

/// One call for every line. A last line without a line end is read too, as in a file.
fn through_line_reader(file: &[u8]) -> Read {
    let (mut reader, mut rows) = (LineReader::default(), Vec::new());
    for (number, line) in (1..).zip(file.split(|byte| *byte == b'\n')) {
        match reader.read(number, line) {
            Ok(Line::Blank | Line::Header) => {}
            Ok(Line::Row(result)) => rows.push((number, result)),
            Err(error) => return (rows, Some(error.to_string())),
        }
    }
    (rows, None)
}

/// What the line reader found, after a check that the file reader found exactly the same.
fn in_both_readers(file: impl AsRef<[u8]>) -> Read {
    let found = through_line_reader(file.as_ref());
    assert_eq!(found, through_file_reader(file.as_ref()));
    found
}

/// The lines of the rows that were read, and of those that were bad.
fn lines(file: impl AsRef<[u8]>) -> (Vec<u64>, Vec<u64>) {
    let (rows, stop) = in_both_readers(file);
    assert_eq!(stop, None);
    let of = |good: bool| {
        rows.iter().filter(|(_, result)| result.is_ok() == good).map(|(line, _)| *line).collect()
    };
    (of(true), of(false))
}

#[test]
fn p13_line_reader_counts_lines_like_the_file_reader() {
    let file = "\n \ntype,client,tx,amount\r\n\ndeposit,1,1,5\r\n\" \"\n\t\nDeposit,1,2,5\n\
                dispute,1,1\nwithdrawal,1,3,2";
    assert_eq!(lines(file), (vec![5, 9, 10], vec![8]));
}

#[test]
fn p1_line_reader_takes_the_first_line_that_is_not_blank_as_header() {
    assert_eq!(lines("\n\n \namount,tx,client,type\n5,1,2,deposit\n"), (vec![5], vec![]));
    assert_eq!(lines("\n\n"), (vec![], vec![]));
    assert_eq!(lines(""), (vec![], vec![]));
}

#[test]
fn p10_line_reader_reports_invalid_utf8() {
    let (rows, stop) = in_both_readers(b"type,client,tx,amount\ndeposit,1,1,\xff\n");
    assert_eq!(rows, [(2, Err(BadRow::Encoding))]);
    assert_eq!(stop, None);
}

#[test]
fn p11_line_reader_stops_at_an_open_quote() {
    let file = "type,client,tx,amount\ndeposit,1,1,5\ndeposit,1,2,\"5\ndeposit,1,3,5\n";
    let (rows, stop) = in_both_readers(file);
    assert_eq!(rows.len(), 1);
    assert_eq!(stop, Some(format!("{LINE_BREAK}3")));

    let (_, stop) = in_both_readers("type,client,tx,amount\ndeposit,1,1\r,5\n");
    assert_eq!(stop, Some(format!("{LINE_BREAK}2")));
}

#[test]
fn p11_line_reader_names_the_line_of_the_open_quote() {
    let file = b"type,client,tx,amount\n\n\ndeposit,1,2,\"5\n";
    assert_eq!(through_file_reader(file).1, Some(format!("{LINE_BREAK}2")));
    assert_eq!(through_line_reader(file).1, Some(format!("{LINE_BREAK}4")));
}

#[test]
fn p14_line_reader_ignores_a_mark_only_at_the_very_start() {
    let header = "type,client,tx,amount\n";
    assert_eq!(lines(format!("\u{feff}{header}deposit,1,1,5\n")), (vec![2], vec![]));
    assert_eq!(lines(format!("\u{feff}\n{header}deposit,1,1,5\n")), (vec![3], vec![]));
    assert_eq!(lines(format!("{header}\u{feff}deposit,1,1,5\n")), (vec![], vec![2]));

    for file in [format!("\n\u{feff}{header}"), format!("\u{feff}\u{feff}{header}")] {
        let (_, stop) = in_both_readers(&file);
        assert_eq!(stop.as_deref(), Some("column `type` is missing"), "{file:?}");
    }
}

#[test]
fn e3_line_reader_stops_at_a_wrong_header() {
    let (_, stop) = in_both_readers("type,client,tx\ndispute,1,1\n");
    assert_eq!(stop.as_deref(), Some("column `amount` is missing"));
    let (_, stop) = in_both_readers(b"type,client,tx,amount,\xff\n");
    assert_eq!(stop.as_deref(), Some("header is not valid UTF-8"));
}
