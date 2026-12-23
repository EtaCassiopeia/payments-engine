#![deny(clippy::as_conversions)]
// Tests may use normal arithmetic. Clippy still checks this code in the normal build.
#![cfg_attr(not(test), deny(clippy::arithmetic_side_effects))]

mod amount;

pub use amount::{Amount, Balance, ParseAmountError};
