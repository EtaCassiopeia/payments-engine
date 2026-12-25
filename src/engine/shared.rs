//! The ledger of `Engine` behind locks, for many threads (D26).
//!
//! A row locks the account of its client first, and then the part of its ID. So a row that waits
//! for a busy client holds nothing, and only the rows of that client wait. With the part first,
//! the waiting rows of one busy client would hold most parts, and every other client would wait
//! behind them. A row holds both locks until it is done, so that no other row sees a used ID
//! without its deposit, or a state without its money.

#[cfg(not(loom))]
use std::sync::{Mutex, MutexGuard};

// With these, loom can try every interleaving of the locks.
#[cfg(loom)]
use loom::sync::{Mutex, MutexGuard};

use super::ledger::Records;
use super::{Account, ClientId, Rejection, Transaction, TxId};

/// One slot for each possible client ID.
const CLIENTS: usize = 65_536;
const PARTS: usize = 64;

pub struct SharedEngine {
    /// The index is the client ID. A slot is empty until the client is created (R11).
    accounts: Box<[Mutex<Option<Account>>]>,
    /// The used IDs in parts, so that two rows share a lock only if their IDs share a part.
    records: Box<[Mutex<Records>]>,
}

impl Default for SharedEngine {
    fn default() -> Self {
        SharedEngine::with_sizes(CLIENTS, PARTS)
    }
}

impl SharedEngine {
    fn with_sizes(clients: usize, parts: usize) -> Self {
        SharedEngine {
            accounts: (0..clients).map(|_| Mutex::new(None)).collect(),
            records: (0..parts).map(|_| Mutex::new(Records::default())).collect(),
        }
    }

    /// The same results as `Engine::apply`.
    pub fn apply(&self, transaction: Transaction) -> Result<(), Rejection> {
        // The ID comes before the client: if it is wrong, the client can be wrong too.
        match transaction {
            Transaction::Deposit { client, tx, amount } => {
                let (mut account, mut records) = self.lock(client, &tx);
                let record = records.use_id(tx)?;
                record.deposit(account.get_or_insert_default(), client, amount)
            }
            Transaction::Withdrawal { client, tx, amount } => {
                let (mut account, mut records) = self.lock(client, &tx);
                records.use_id(tx)?;
                account.get_or_insert_default().withdraw(amount)
            }
            Transaction::Claim { client, tx, step } => {
                let (mut account, mut records) = self.lock(client, &tx);
                let deposit = records.deposit_of(client, tx)?;
                let account =
                    account.as_mut().expect("the account is created before its deposit is stored");
                deposit.claim(step, account)
            }
        }
    }

    /// Every account as it was at one single moment, sorted by client.
    pub fn balances(&self) -> Vec<(ClientId, Account)> {
        // All the locks are held together. If each account was copied under its own lock only,
        // the result could show the second row of a connection without its first, which is a
        // state that never existed. They are taken in rising order, and a row holds only one of
        // them, so the two cannot wait for each other.
        let slots: Vec<_> = self.accounts.iter().map(locked).collect();
        let account = |(slot, client): (&MutexGuard<'_, Option<Account>>, u16)| {
            Some((ClientId(client), slot.as_ref()?.clone()))
        };
        slots.iter().zip(0..=u16::MAX).filter_map(account).collect()
    }

    /// The only place that locks for a row, so the order is written once.
    fn lock(
        &self,
        client: ClientId,
        tx: &TxId,
    ) -> (MutexGuard<'_, Option<Account>>, MutexGuard<'_, Records>) {
        let account = self.accounts.get(usize::from(client.0));
        let account = locked(account.expect("there is a slot for every client ID"));
        let id = usize::try_from(tx.0).expect("the slots need a `usize` of 32 bits too");
        let part = id.checked_rem(self.records.len()).expect("there is at least one part");
        let records = self.records.get(part).expect("a remainder is below the number of parts");
        (account, locked(records))
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic under a lock is a bug, and it may have left a balance half changed (D29).
    mutex.lock().expect("no row goes on after a panic under this lock")
}

/// A few threads on a ledger with two slots and two parts, in every interleaving.
#[cfg(test)]
#[cfg(loom)]
mod loom_tests {
    use loom::sync::Arc;
    use loom::thread;

    use super::super::{ClaimStep, Engine};
    use super::*;

    /// The client and the ID. Every amount is 5.
    #[derive(Clone, Copy)]
    enum Row {
        Deposit(u16, u32),
        Withdrawal(u16, u32),
        Dispute(u16, u32),
        Balances,
    }

    #[derive(Debug, PartialEq)]
    enum Answer {
        Row(Result<(), Rejection>),
        Balances(Vec<(ClientId, Account)>),
    }

    impl Row {
        /// `None` for a balances report.
        fn transaction(self) -> Option<Transaction> {
            let amount = "5".parse().unwrap();
            let ids = |client, tx| (ClientId(client), TxId(tx));
            Some(match self {
                Row::Deposit(client, tx) => {
                    let (client, tx) = ids(client, tx);
                    Transaction::Deposit { client, tx, amount }
                }
                Row::Withdrawal(client, tx) => {
                    let (client, tx) = ids(client, tx);
                    Transaction::Withdrawal { client, tx, amount }
                }
                Row::Dispute(client, tx) => {
                    let (client, tx) = ids(client, tx);
                    Transaction::Claim { client, tx, step: ClaimStep::Dispute }
                }
                Row::Balances => return None,
            })
        }

        fn on_shared(self, engine: &SharedEngine) -> Answer {
            match self.transaction() {
                Some(transaction) => Answer::Row(engine.apply(transaction)),
                None => Answer::Balances(engine.balances()),
            }
        }

        fn on_engine(self, engine: &mut Engine) -> Answer {
            match self.transaction() {
                Some(transaction) => Answer::Row(engine.apply(transaction)),
                None => Answer::Balances(balances(engine)),
            }
        }
    }

    fn balances(engine: &Engine) -> Vec<(ClientId, Account)> {
        engine.accounts().map(|(client, account)| (client, account.clone())).collect()
    }

    /// The answers of every thread and the final balances, if `Engine` runs the rows one at a
    /// time. `order` names the thread of each next row.
    fn one_at_a_time(
        before: &[Row],
        threads: &[&[Row]],
        order: &[usize],
    ) -> (Vec<Vec<Answer>>, Vec<(ClientId, Account)>) {
        let mut engine = Engine::default();
        for row in before {
            row.on_engine(&mut engine);
        }
        let mut answers: Vec<Vec<Answer>> = threads.iter().map(|_| Vec::new()).collect();
        for thread in order {
            let row = threads[*thread][answers[*thread].len()];
            answers[*thread].push(row.on_engine(&mut engine));
        }
        (answers, balances(&engine))
    }

    /// Every order that keeps the rows of each thread in their order.
    fn orders(left: &mut [usize], order: &mut Vec<usize>, all: &mut Vec<Vec<usize>>) {
        if left.iter().all(|rows| *rows == 0) {
            all.push(order.clone());
        }
        for thread in 0..left.len() {
            if left[thread] > 0 {
                left[thread] -= 1;
                order.push(thread);
                orders(left, order, all);
                order.pop();
                left[thread] += 1;
            }
        }
    }

    /// Runs `before` alone, and then the threads at the same time. Whatever the interleaving,
    /// the result must be the one of `Engine` for some order.
    fn check(before: &'static [Row], threads: &'static [&'static [Row]]) {
        let mut all = Vec::new();
        let mut left: Vec<usize> = threads.iter().map(|rows| rows.len()).collect();
        orders(&mut left, &mut Vec::new(), &mut all);
        let allowed: Vec<_> =
            all.iter().map(|order| one_at_a_time(before, threads, order)).collect();

        loom::model(move || {
            let engine = Arc::new(SharedEngine::with_sizes(2, 2));
            for row in before {
                row.on_shared(&engine);
            }
            let run = |rows: &'static [Row]| {
                let engine = Arc::clone(&engine);
                thread::spawn(move || rows.iter().map(|row| row.on_shared(&engine)).collect())
            };
            let running: Vec<_> = threads.iter().map(|rows| run(rows)).collect();
            let answers: Vec<Vec<Answer>> =
                running.into_iter().map(|thread| thread.join().unwrap()).collect();
            let seen = (answers, engine.balances());
            assert!(allowed.contains(&seen), "no order of single rows gives {seen:?}");
        });
    }

    #[test]
    fn l1_same_id_on_two_connections() {
        check(&[], &[&[Row::Deposit(0, 1)], &[Row::Deposit(1, 1)]]);
    }

    /// The second thread sees that the ID is used. So it must also see the deposit.
    #[test]
    fn l1_dispute_behind_a_repeated_id() {
        check(&[], &[&[Row::Deposit(0, 1)], &[Row::Deposit(1, 1), Row::Dispute(1, 1)]]);
    }

    #[test]
    fn l1_two_disputes_of_one_deposit() {
        check(&[Row::Deposit(0, 1)], &[&[Row::Dispute(0, 1)], &[Row::Dispute(0, 1)]]);
    }

    /// One client, and two IDs in the same part: both threads need the same two locks.
    #[test]
    fn l1_withdrawal_and_dispute_of_one_client() {
        check(&[Row::Deposit(0, 1)], &[&[Row::Withdrawal(0, 3)], &[Row::Dispute(0, 1)]]);
    }

    /// The report may show no deposit, the first one or both, but never the second one alone.
    #[test]
    fn l2_report_is_from_one_moment() {
        check(&[], &[&[Row::Deposit(0, 1), Row::Deposit(1, 2)], &[Row::Balances]]);
    }
}

// These use real threads and the locks of the standard library.
#[cfg(test)]
#[cfg(not(loom))]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::thread;
    use std::time::Duration;

    use super::super::ClaimStep::{self, *};
    use super::super::Rejection::*;
    use super::*;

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

    /// Every client with available / held / total, and if it is locked.
    fn balances(engine: &SharedEngine) -> Vec<(u16, String)> {
        let text = |account: Account| {
            let locked = if account.is_locked() { ", locked" } else { "" };
            format!("{} / {} / {}{locked}", account.available(), account.held(), account.total())
        };
        engine.balances().into_iter().map(|(client, account)| (client.0, text(account))).collect()
    }

    fn expected(accounts: &[(u16, &str)]) -> Vec<(u16, String)> {
        accounts.iter().map(|(client, money)| (*client, money.to_string())).collect()
    }

    /// Holds the account of client 1, starts the row in a second thread, and checks that every
    /// part is free while the row waits.
    ///
    /// The test cannot see that the row has reached the lock, so it gives it some time. If the
    /// row is slower than that, the test passes without having checked anything.
    fn waiting_row_holds_no_part(engine: &SharedEngine, row: Transaction) {
        let account = engine.accounts[1].lock().unwrap();
        thread::scope(|scope| {
            let waiting = scope.spawn(|| engine.apply(row));
            thread::sleep(Duration::from_millis(100));
            assert!(!waiting.is_finished());
            for (number, part) in engine.records.iter().enumerate() {
                assert!(part.try_lock().is_ok(), "part {number} is held");
            }
            drop(account);
            assert_eq!(waiting.join().unwrap(), Ok(()));
        });
    }

    #[test]
    fn r2_r3_r5_whole_history() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(deposit(1, 1, "100")), Ok(()));
        assert_eq!(engine.apply(withdrawal(1, 2, "80")), Ok(()));
        assert_eq!(engine.apply(withdrawal(1, 3, "30")), Err(InsufficientFunds));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Ok(()));
        assert_eq!(balances(&engine), expected(&[(1, "-80.0000 / 100.0000 / 20.0000")]));
        assert_eq!(engine.apply(claim(1, 1, Chargeback)), Ok(()));
        assert_eq!(balances(&engine), expected(&[(1, "-80.0000 / 0.0000 / -80.0000, locked")]));
        assert_eq!(engine.apply(claim(1, 1, Resolve)), Err(ChargedBack));
    }

    #[test]
    fn r6_claim_for_withdrawal_or_refused_deposit_is_ignored() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(withdrawal(1, 1, "5")), Err(InsufficientFunds));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Err(NotADeposit));
        assert_eq!(engine.apply(claim(1, 9, Dispute)), Err(NotADeposit));
    }

    #[test]
    fn r7_claim_from_other_client_is_ignored() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(deposit(2, 2, "7")), Ok(()));
        assert_eq!(engine.apply(claim(2, 1, Dispute)), Err(OtherClient));
        let untouched = [(1, "5.0000 / 0.0000 / 5.0000"), (2, "7.0000 / 0.0000 / 7.0000")];
        assert_eq!(balances(&engine), expected(&untouched));
    }

    #[test]
    fn r10_repeated_id_is_checked_before_the_lock() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 1, Chargeback)), Ok(()));
        assert_eq!(engine.apply(deposit(1, 1, "5")), Err(RepeatedId));
        assert_eq!(engine.apply(deposit(1, 2, "5")), Err(AccountLocked));
        assert_eq!(engine.apply(withdrawal(1, 2, "5")), Err(RepeatedId));
    }

    #[test]
    fn r10_id_is_shared_by_all_parts_and_clients() {
        let engine = SharedEngine::default();
        // 1 and 65 are in the same part, 2 is in another one.
        for (client, tx) in [(1, 1), (2, 65), (3, 2)] {
            assert_eq!(engine.apply(deposit(client, tx, "5")), Ok(()));
            assert_eq!(engine.apply(deposit(4, tx, "5")), Err(RepeatedId));
        }
        assert_eq!(engine.apply(claim(2, 65, Dispute)), Ok(()));
        assert_eq!(engine.apply(claim(1, 65, Dispute)), Err(OtherClient));
    }

    #[test]
    fn r11_refused_row_creates_client() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(withdrawal(1, 1, "5")), Err(InsufficientFunds));
        assert_eq!(balances(&engine), expected(&[(1, "0.0000 / 0.0000 / 0.0000")]));
    }

    #[test]
    fn r11_repeated_id_does_not_create_client() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(deposit(2, 1, "5")), Err(RepeatedId));
        assert_eq!(engine.apply(withdrawal(3, 1, "5")), Err(RepeatedId));
        assert_eq!(balances(&engine), expected(&[(1, "5.0000 / 0.0000 / 5.0000")]));
    }

    #[test]
    fn r11_claim_does_not_create_client() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        assert_eq!(engine.apply(claim(2, 9, Dispute)), Err(NotADeposit));
        assert_eq!(engine.apply(claim(2, 1, Dispute)), Err(OtherClient));
        assert_eq!(balances(&engine), expected(&[(1, "5.0000 / 0.0000 / 5.0000")]));
    }

    #[test]
    fn i7_balances_are_sorted_by_client() {
        let engine = SharedEngine::default();
        for (tx, client) in [(1, 300), (2, 0), (3, 65_535), (4, 10)] {
            assert_eq!(engine.apply(deposit(client, tx, "1")), Ok(()));
        }
        let clients: Vec<u16> = engine.balances().into_iter().map(|(client, _)| client.0).collect();
        assert_eq!(clients, [0, 10, 300, 65_535]);
    }

    #[test]
    fn waiting_deposit_holds_no_part() {
        waiting_row_holds_no_part(&SharedEngine::default(), deposit(1, 1, "5"));
    }

    #[test]
    fn waiting_claim_holds_no_part() {
        let engine = SharedEngine::default();
        assert_eq!(engine.apply(deposit(1, 1, "5")), Ok(()));
        waiting_row_holds_no_part(&engine, claim(1, 1, Dispute));
    }

    #[test]
    fn poisoned_lock_is_not_entered_again() {
        let engine = SharedEngine::default();
        let panicked = thread::scope(|scope| {
            let holder = scope.spawn(|| {
                let _account = engine.accounts[1].lock().unwrap();
                panic!("a bug under the lock");
            });
            holder.join().is_err()
        });
        assert!(panicked);

        let row = catch_unwind(AssertUnwindSafe(|| engine.apply(deposit(1, 1, "5"))));
        assert!(row.is_err(), "the row went on: {row:?}");
        let report = catch_unwind(AssertUnwindSafe(|| engine.balances()));
        assert!(report.is_err(), "the report went on");
        // A client with another account and another part is not stopped by this lock.
        assert_eq!(engine.apply(deposit(2, 2, "5")), Ok(()));
    }
}
