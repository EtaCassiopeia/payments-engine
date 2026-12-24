use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use super::deposit::{Deposit, DepositState};
use super::{Account, Amount, ClientId, Rejection, Transaction, TxId};

#[derive(Default)]
pub struct Engine {
    accounts: BTreeMap<ClientId, Account>,
    records: Records,
}

/// One record for each used ID.
#[derive(Default)]
pub(super) struct Records(HashMap<TxId, Record>);

/// What we know about a used ID.
pub(super) enum Record {
    Deposit(Deposit),
    /// A withdrawal, or a deposit that was refused.
    OnlyUsed,
}

impl Engine {
    /// An error means that no balance and no claim state changed. A deposit or withdrawal still
    /// uses its ID and creates its client, unless the ID was already used.
    pub fn apply(&mut self, transaction: Transaction) -> Result<(), Rejection> {
        // The ID comes before the client: if it is wrong, the client can be wrong too.
        match transaction {
            Transaction::Deposit { client, tx, amount } => {
                let record = self.records.use_id(tx)?;
                let account = self.accounts.entry(client).or_default();
                record.deposit(account, client, amount)
            }
            Transaction::Withdrawal { client, tx, amount } => {
                self.records.use_id(tx)?;
                self.accounts.entry(client).or_default().withdraw(amount)
            }
            Transaction::Claim { client, tx, step } => {
                let deposit = self.records.deposit_of(client, tx)?;
                let account = self
                    .accounts
                    .get_mut(&client)
                    .expect("the account is created before its deposit is stored");
                deposit.claim(step, account)
            }
        }
    }

    /// Sorted by client.
    pub fn accounts(&self) -> impl Iterator<Item = (ClientId, &Account)> {
        self.accounts.iter().map(|(client, account)| (*client, account))
    }
}

impl Records {
    /// The ID stays used, also if the row is refused afterwards (R10).
    pub(super) fn use_id(&mut self, tx: TxId) -> Result<&mut Record, Rejection> {
        let Entry::Vacant(entry) = self.0.entry(tx) else {
            return Err(Rejection::RepeatedId);
        };
        Ok(entry.insert(Record::OnlyUsed))
    }

    /// The deposit that a claim of this client is about (R6, R7).
    pub(super) fn deposit_of(
        &mut self,
        client: ClientId,
        tx: TxId,
    ) -> Result<&mut Deposit, Rejection> {
        let Some(Record::Deposit(deposit)) = self.0.get_mut(&tx) else {
            return Err(Rejection::NotADeposit);
        };
        if deposit.client != client {
            return Err(Rejection::OtherClient);
        }
        Ok(deposit)
    }
}

impl Record {
    /// Adds the money. Only an accepted deposit is stored, so only that can be disputed (R6).
    pub(super) fn deposit(
        &mut self,
        account: &mut Account,
        client: ClientId,
        amount: Amount,
    ) -> Result<(), Rejection> {
        account.deposit(amount)?;
        *self = Record::Deposit(Deposit { client, amount, state: DepositState::Normal });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::ClaimStep::{self, *};
    use super::Rejection::*;
    use super::*;

    const MAX_AMOUNT: &str = "1844674407370955.1615";

    fn deposit(client: u16, tx: u32, amount: &str) -> Transaction {
        let amount = amount.parse().unwrap();
        Transaction::Deposit { client: ClientId(client), tx: TxId(tx), amount }
    }

    fn withdrawal(client: u16, tx: u32, amount: &str) -> Transaction {
        let amount = amount.parse().unwrap();
        Transaction::Withdrawal { client: ClientId(client), tx: TxId(tx), amount }
    }

    fn claim(client: u16, tx: u32, step: ClaimStep) -> Transaction {
        Transaction::Claim { client: ClientId(client), tx: TxId(tx), step }
    }

    /// available / held / total of one client, and if it is locked
    fn state(engine: &Engine, client: u16) -> String {
        let (_, account) = engine.accounts().find(|(id, _)| id.0 == client).unwrap();
        let locked = if account.is_locked() { ", locked" } else { "" };
        format!("{} / {} / {}{locked}", account.available(), account.held(), account.total())
    }

    /// Every client with its available money, in the order of the engine.
    fn available(engine: &Engine) -> Vec<(u16, String)> {
        engine.accounts().map(|(client, a)| (client.0, a.available().to_string())).collect()
    }

    fn expected(accounts: &[(u16, &str)]) -> Vec<(u16, String)> {
        accounts.iter().map(|(client, money)| (*client, money.to_string())).collect()
    }

    #[test]
    fn r2_withdrawal_takes_from_the_deposit() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(withdrawal(1, 2, "2")), Ok(()));
        assert_eq!(available(&engine), expected(&[(1, "3.0000")]));
    }

    #[test]
    fn r6_claim_for_unknown_id_is_ignored() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        for step in [Dispute, Resolve, Chargeback] {
            assert_eq!(engine.apply(claim(1, 9, step)), Err(NotADeposit));
        }
        assert_eq!(state(&engine, 1), "5.0000 / 0.0000 / 5.0000");
    }

    #[test]
    fn r6_claim_for_withdrawal_is_ignored() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(withdrawal(1, 2, "2")), Ok(()));
        assert_eq!(engine.apply(claim(1, 2, Dispute)), Err(NotADeposit));
        assert_eq!(state(&engine, 1), "3.0000 / 0.0000 / 3.0000");
    }

    #[test]
    fn r6_claim_for_refused_deposit_is_ignored() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, MAX_AMOUNT)), Err(Overflow));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Err(NotADeposit));
        assert_eq!(state(&engine, 1), "0.0000 / 0.0000 / 0.0000");
    }

    #[test]
    fn r7_claim_from_other_client_is_ignored() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(deposit(2, 2, "7")), Ok(()));
        assert_eq!(engine.apply(claim(2, 1, Dispute)), Err(OtherClient));
        assert_eq!(state(&engine, 1), "5.0000 / 0.0000 / 5.0000");
        assert_eq!(state(&engine, 2), "7.0000 / 0.0000 / 7.0000");
    }

    #[test]
    fn r7_client_is_checked_before_the_state() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(claim(2, 1, Resolve)), Err(OtherClient));
    }

    #[test]
    fn r8_new_state_is_stored() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Err(AlreadyDisputed));
        assert_eq!(state(&engine, 1), "0.0000 / 5.0000 / 5.0000");
        assert_eq!(engine.apply(claim(1, 1, Resolve)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Resolve)), Err(NotDisputed));
        assert_eq!(state(&engine, 1), "5.0000 / 0.0000 / 5.0000");
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Chargeback)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Chargeback)), Err(ChargedBack));
        assert_eq!(state(&engine, 1), "0.0000 / 0.0000 / 0.0000, locked");
    }

    #[test]
    fn r9_locked_account_accepts_every_claim() {
        let mut engine = Engine::default();
        for (tx, amount) in [(1, "100"), (2, "50"), (3, "30")] {
            assert_eq!(engine.apply(deposit(1, tx, amount)), Ok(()));
        }
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 2, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Chargeback)), Ok(()));
        assert_eq!(state(&engine, 1), "30.0000 / 50.0000 / 80.0000, locked");

        assert_eq!(engine.apply(claim(1, 2, Resolve)), Ok(()));
        assert_eq!(state(&engine, 1), "80.0000 / 0.0000 / 80.0000, locked");
        assert_eq!(engine.apply(claim(1, 3, Dispute)), Ok(()));
        assert_eq!(state(&engine, 1), "50.0000 / 30.0000 / 80.0000, locked");
        assert_eq!(engine.apply(claim(1, 3, Chargeback)), Ok(()));
        assert_eq!(state(&engine, 1), "50.0000 / 0.0000 / 50.0000, locked");
    }

    #[test]
    fn r10_ignored_claim_does_not_use_the_id() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Err(NotADeposit));
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
    }

    #[test]
    fn r10_repeated_id_is_checked_before_the_lock() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Chargeback)), Ok(()));
        assert_eq!(engine.apply(deposit(1, 1, "5")), Err(RepeatedId));
        assert_eq!(engine.apply(deposit(1, 2, "5")), Err(AccountLocked));
        assert_eq!(engine.apply(deposit(1, 2, "5")), Err(RepeatedId));
    }

    #[test]
    fn r10_repeated_id_is_refused() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(deposit(1, 1, "5")), Err(RepeatedId));
        assert_eq!(engine.apply(withdrawal(1, 1, "2")), Err(RepeatedId));
        assert_eq!(available(&engine), expected(&[(1, "5.0000")]));
    }

    #[test]
    fn r10_id_of_refused_row_is_used() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(withdrawal(1, 1, "5")), Err(InsufficientFunds));
        assert_eq!(engine.apply(deposit(1, 1, "5")), Err(RepeatedId));
        assert_eq!(available(&engine), expected(&[(1, "0.0000")]));
    }

    #[test]
    fn r10_id_is_shared_by_all_clients() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(deposit(2, 2, "7")), Ok(()));
        assert_eq!(engine.apply(deposit(2, 1, "5")), Err(RepeatedId));
        assert_eq!(available(&engine), expected(&[(1, "5.0000"), (2, "7.0000")]));
    }

    #[test]
    fn r10_repeated_id_is_checked_before_the_funds() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(withdrawal(1, 1, "9")), Err(RepeatedId));
        assert_eq!(engine.apply(deposit(1, 1, MAX_AMOUNT)), Err(RepeatedId));
    }

    #[test]
    fn r11_refused_withdrawal_creates_client() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(withdrawal(1, 1, "5")), Err(InsufficientFunds));
        assert_eq!(available(&engine), expected(&[(1, "0.0000")]));
    }

    #[test]
    fn r11_refused_deposit_creates_client() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, MAX_AMOUNT)), Err(Overflow));
        assert_eq!(available(&engine), expected(&[(1, "0.0000")]));
    }

    #[test]
    fn r11_repeated_id_does_not_create_client() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(deposit(2, 1, "5")), Err(RepeatedId));
        assert_eq!(available(&engine), expected(&[(1, "5.0000")]));
    }

    #[test]
    fn r11_claim_does_not_create_client() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(claim(2, 9, Dispute)), Err(NotADeposit));
        assert_eq!(engine.apply(claim(2, 1, Dispute)), Err(OtherClient));
        assert_eq!(available(&engine), expected(&[(1, "5.0000")]));
    }

    #[test]
    fn r13_zero_deposit_can_be_charged_back() {
        let mut engine = Engine::default();
        assert_eq!(engine.apply(deposit(1, 1, "0")), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Chargeback)), Ok(()));
        assert_eq!(state(&engine, 1), "0.0000 / 0.0000 / 0.0000, locked");
    }

    #[test]
    fn i7_accounts_are_sorted_by_client() {
        let mut engine = Engine::default();
        for (tx, client) in [(1, 300), (2, 2), (3, 65_535), (4, 10)] {
            assert_eq!(engine.apply(deposit(client, tx, "1")), Ok(()));
        }
        let clients: Vec<u16> = engine.accounts().map(|(client, _)| client.0).collect();
        assert_eq!(clients, [2, 10, 300, 65_535]);
    }
}
