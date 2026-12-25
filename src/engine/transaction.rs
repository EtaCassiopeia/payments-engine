use super::Amount;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ClientId(pub u16);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TxId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimStep {
    Dispute,
    Resolve,
    Chargeback,
}

/// In a claim, `tx` is the ID of the deposit that the claim is about.
#[derive(Debug, Eq, PartialEq)]
pub enum Transaction {
    Deposit { client: ClientId, tx: TxId, amount: Amount },
    Withdrawal { client: ClientId, tx: TxId, amount: Amount },
    Claim { client: ClientId, tx: TxId, step: ClaimStep },
}
