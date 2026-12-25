use thiserror::Error;

/// Why a transaction was not applied.
#[derive(Debug, Eq, Error, PartialEq)]
pub enum Rejection {
    #[error("transaction ID was already used")]
    RepeatedId,
    #[error("account is locked")]
    AccountLocked,
    #[error("not enough available funds")]
    InsufficientFunds,
    #[error("a balance would be out of range")]
    Overflow,
    #[error("no accepted deposit has this ID")]
    NotADeposit,
    #[error("deposit belongs to another client")]
    OtherClient,
    #[error("deposit is already disputed")]
    AlreadyDisputed,
    #[error("deposit is not disputed")]
    NotDisputed,
    #[error("deposit was already charged back")]
    ChargedBack,
}
