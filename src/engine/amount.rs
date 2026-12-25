use std::str::FromStr;
use std::{fmt, iter};

use thiserror::Error;

const DECIMALS: usize = 4;
/// 1.0000 in ten-thousandths: a 1 with `DECIMALS` zeros.
const ONE: u64 = 10_000;

/// Money that is never negative, in ten-thousandths.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Amount(u64);

impl Amount {
    pub(super) fn checked_add(self, other: Amount) -> Option<Amount> {
        self.0.checked_add(other.0).map(Amount)
    }

    pub(super) fn checked_sub(self, other: Amount) -> Option<Amount> {
        self.0.checked_sub(other.0).map(Amount)
    }
}

/// Money that can be negative, in ten-thousandths.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Balance(i64);

impl Balance {
    /// A negative balance covers nothing, not even zero.
    pub(super) fn covers(self, amount: Amount) -> bool {
        u64::try_from(self.0).is_ok_and(|balance| balance >= amount.0)
    }

    pub(super) fn checked_add(self, amount: Amount) -> Option<Balance> {
        self.0.checked_add_unsigned(amount.0).map(Balance)
    }

    pub(super) fn checked_sub(self, amount: Amount) -> Option<Balance> {
        self.0.checked_sub_unsigned(amount.0).map(Balance)
    }
}

#[derive(Debug, Eq, Error, PartialEq)]
pub enum ParseAmountError {
    #[error("unexpected character {0:?}")]
    UnexpectedCharacter(char),
    #[error("no digits")]
    NoDigits,
    #[error("more than four decimals")]
    TooManyDecimals,
    #[error("too large")]
    TooLarge,
}

impl FromStr for Amount {
    type Err = ParseAmountError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut seen_dot = false;
        for character in text.chars() {
            match character {
                '0'..='9' => {}
                '.' if !seen_dot => seen_dot = true,
                _ => return Err(ParseAmountError::UnexpectedCharacter(character)),
            }
        }

        let (whole, decimals) = text.split_once('.').unwrap_or((text, ""));
        if whole.is_empty() && decimals.is_empty() {
            return Err(ParseAmountError::NoDigits);
        }
        let decimals = decimals.trim_end_matches('0');
        if decimals.len() > DECIMALS {
            return Err(ParseAmountError::TooManyDecimals);
        }

        // With exactly four decimals, all digits together are the number of ten-thousandths.
        let four_decimals = decimals.chars().chain(iter::repeat('0')).take(DECIMALS);
        whole
            .chars()
            .chain(four_decimals)
            .try_fold(0_u64, |value, digit| {
                // `to_digit` can't fail: the loop above let only 0 to 9 and one dot through.
                value.checked_mul(10)?.checked_add(digit.to_digit(10)?.into())
            })
            .map(Amount)
            .ok_or(ParseAmountError::TooLarge)
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:0DECIMALS$}", self.0 / ONE, self.0 % ONE)
    }
}

impl fmt::Display for Balance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The whole part of -0.5 is 0, so the sign has to be printed on its own.
        let sign = if self.0 < 0 { "-" } else { "" };
        write!(f, "{sign}{}", Amount(self.0.unsigned_abs()))
    }
}

#[cfg(test)]
mod tests {
    use super::ParseAmountError::*;
    use super::*;

    #[test]
    fn p9_valid_amounts() {
        let many_zeros = format!("{}7.1", "0".repeat(100));
        let cases = [
            ("5", 50_000),
            ("5.", 50_000),
            (".5", 5_000),
            ("007.10", 71_000),
            (many_zeros.as_str(), 71_000),
            ("1.50000", 15_000),
            ("0", 0),
            ("0.0001", 1),
        ];
        for (text, ten_thousandths) in cases {
            assert_eq!(text.parse(), Ok(Amount(ten_thousandths)), "{text:?}");
        }
    }

    #[test]
    fn p9_bad_amounts_and_reasons() {
        let cases = [
            ("-1", UnexpectedCharacter('-')),
            ("-0", UnexpectedCharacter('-')),
            ("+5", UnexpectedCharacter('+')),
            ("1e2", UnexpectedCharacter('e')),
            ("1_000", UnexpectedCharacter('_')),
            ("1 000", UnexpectedCharacter(' ')),
            ("1.2.3", UnexpectedCharacter('.')),
            ("٣", UnexpectedCharacter('٣')),
            ("", NoDigits),
            (".", NoDigits),
            ("1.00005", TooManyDecimals),
            ("1844674407370955.1616", TooLarge),
        ];
        for (text, reason) in cases {
            assert_eq!(text.parse::<Amount>(), Err(reason), "{text:?}");
        }
    }

    #[test]
    fn p9_largest_amount() {
        assert_eq!("1844674407370955.1615".parse(), Ok(Amount(u64::MAX)));
        assert_eq!("1844674407370955.1616".parse::<Amount>(), Err(TooLarge));
        assert_eq!("9".repeat(100).parse::<Amount>(), Err(TooLarge));
    }

    #[test]
    fn p9_first_fault_is_reported() {
        let huge = "9".repeat(100);
        let cases = [
            ("-1.00005".to_string(), UnexpectedCharacter('-')),
            (".x".to_string(), UnexpectedCharacter('x')),
            (format!("{huge}x"), UnexpectedCharacter('x')),
            (format!("{huge}.00005"), TooManyDecimals),
        ];
        for (text, reason) in cases {
            assert_eq!(text.parse::<Amount>(), Err(reason), "{text:?}");
        }
    }

    #[test]
    fn p9_unexpected_character_is_printed_escaped() {
        assert_eq!(UnexpectedCharacter('e').to_string(), "unexpected character 'e'");
        assert_eq!(UnexpectedCharacter('\u{1b}').to_string(), r"unexpected character '\u{1b}'");
    }

    #[test]
    fn i8_four_decimals() {
        assert_eq!(Amount(15_000).to_string(), "1.5000");
        assert_eq!(Amount(0).to_string(), "0.0000");
        assert_eq!(Amount(1).to_string(), "0.0001");
        assert_eq!(Amount(u64::MAX).to_string(), "1844674407370955.1615");
        assert_eq!(Balance(15_000).to_string(), "1.5000");
        assert_eq!(Balance(0).to_string(), "0.0000");
        assert_eq!(Balance(-800_000).to_string(), "-80.0000");
    }

    #[test]
    fn i8_negative_below_one_keeps_its_sign() {
        assert_eq!(Balance(-5_000).to_string(), "-0.5000");
        assert_eq!(Balance(-1).to_string(), "-0.0001");
    }

    #[test]
    fn i8_smallest_balance() {
        assert_eq!(Balance(i64::MIN).to_string(), "-922337203685477.5808");
        assert_eq!(Balance(i64::MAX).to_string(), "922337203685477.5807");
    }
}

/// Run with `cargo kani`. A proof checks every possible value. It calculates in `i128`, where
/// nothing can overflow. `cover!` shows that a case is possible at all.
#[cfg(kani)]
mod proofs {
    use super::*;

    impl kani::Arbitrary for Amount {
        fn any() -> Self {
            Amount(kani::any())
        }
    }

    impl kani::Arbitrary for Balance {
        fn any() -> Self {
            Balance(kani::any())
        }
    }

    impl From<Amount> for i128 {
        fn from(amount: Amount) -> i128 {
            amount.0.into()
        }
    }

    impl From<Balance> for i128 {
        fn from(balance: Balance) -> i128 {
            balance.0.into()
        }
    }

    #[kani::proof]
    fn r2_covers_compares_exactly() {
        let (balance, amount): (Balance, Amount) = (kani::any(), kani::any());
        assert_eq!(balance.covers(amount), i128::from(balance) >= i128::from(amount));
        kani::cover!(balance.covers(amount));
        kani::cover!(!balance.covers(amount));
    }

    #[kani::proof]
    fn r12_arithmetic_is_exact() {
        let (balance, held, amount): (Balance, Amount, Amount) =
            (kani::any(), kani::any(), kani::any());
        let units = i128::from(amount);
        let exact_balance = |units: i128| i64::try_from(units).ok().map(Balance);
        let exact_amount = |units: i128| u64::try_from(units).ok().map(Amount);

        assert_eq!(balance.checked_add(amount), exact_balance(i128::from(balance) + units));
        assert_eq!(balance.checked_sub(amount), exact_balance(i128::from(balance) - units));
        assert_eq!(held.checked_add(amount), exact_amount(i128::from(held) + units));
        assert_eq!(held.checked_sub(amount), exact_amount(i128::from(held) - units));
        kani::cover!(balance.checked_add(amount).is_none());
        kani::cover!(balance.checked_sub(amount).is_none());
        kani::cover!(held.checked_add(amount).is_none());
        kani::cover!(held.checked_sub(amount).is_none());
    }
}
