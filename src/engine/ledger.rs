use std::collections::{BTreeMap, HashSet};

use super::{Account, ClientId, Rejection, Transaction, TxId};

#[derive(Default)]
pub struct Engine {
    accounts: BTreeMap<ClientId, Account>,
    used_ids: HashSet<TxId>,
}

impl Engine {
    /// An error means that no balance changed. The transaction still uses its ID and creates its
    /// client, unless the ID was already used.
    pub fn apply(&mut self, transaction: Transaction) -> Result<(), Rejection> {
        match transaction {
            Transaction::Deposit { client, tx, amount } => {
                self.register(client, tx)?.deposit(amount)
            }
            Transaction::Withdrawal { client, tx, amount } => {
                self.register(client, tx)?.withdraw(amount)
            }
        }
    }

    /// Sorted by client.
    pub fn accounts(&self) -> impl Iterator<Item = (ClientId, &Account)> {
        self.accounts.iter().map(|(client, account)| (*client, account))
    }

    /// Uses the ID and finds or creates the client. The ID comes first: if it is wrong, the client
    /// can be wrong too.
    fn register(&mut self, client: ClientId, tx: TxId) -> Result<&mut Account, Rejection> {
        if !self.used_ids.insert(tx) {
            return Err(Rejection::RepeatedId);
        }
        Ok(self.accounts.entry(client).or_default())
    }
}

#[cfg(test)]
mod tests {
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
    fn i7_accounts_are_sorted_by_client() {
        let mut engine = Engine::default();
        for (tx, client) in [(1, 300), (2, 2), (3, 65_535), (4, 10)] {
            assert_eq!(engine.apply(deposit(client, tx, "1")), Ok(()));
        }
        let clients: Vec<u16> = engine.accounts().map(|(client, _)| client.0).collect();
        assert_eq!(clients, [2, 10, 300, 65_535]);
    }
}
