use thiserror::Error;

/// Why a transaction was not applied.
#[derive(Debug, Error, PartialEq)]
pub enum Rejection {
    #[error("transaction ID was already used")]
    RepeatedId,
    #[error("not enough available funds")]
    InsufficientFunds,
    #[error("a balance would be out of range")]
    Overflow,
}
