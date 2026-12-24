#![deny(clippy::as_conversions)]
// Tests may use normal arithmetic. Clippy still checks this code in the normal build.
#![cfg_attr(not(test), deny(clippy::arithmetic_side_effects))]

#[cfg_attr(not(test), expect(dead_code, reason = "the engine uses it from task 3.2 on"))]
mod account;
mod amount;
mod rejection;

pub use account::Account;
pub use amount::{Amount, Balance, ParseAmountError};
pub use rejection::Rejection;
