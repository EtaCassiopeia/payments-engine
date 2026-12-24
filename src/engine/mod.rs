#![deny(clippy::as_conversions)]
// Tests may use normal arithmetic. Clippy still checks this code in the normal build.
#![cfg_attr(not(test), deny(clippy::arithmetic_side_effects))]

mod account;
mod amount;
#[cfg_attr(not(test), expect(dead_code, reason = "the engine uses it from task 4.2 on"))]
mod deposit;
mod ledger;
mod rejection;
mod transaction;

pub use account::Account;
pub use amount::{Amount, Balance, ParseAmountError};
pub use ledger::Engine;
pub use rejection::Rejection;
pub use transaction::{ClaimStep, ClientId, Transaction, TxId};
