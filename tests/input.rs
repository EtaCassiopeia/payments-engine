//! Random amounts and random files.

use payments_engine::batch::{self, BatchError};
use payments_engine::csv_io::TransactionReader;
use payments_engine::engine::{Amount, ParseAmountError};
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
}
