//! Random histories. The I rules must be true after every row.
//!
//! The tests note which rows the engine accepted, and check that the balances fit to them. They do
//! not check if the engine was right to refuse a row: the tests of the R rules do that.

use std::collections::BTreeMap;
use std::fmt::Display;

use payments_engine::engine::{
    Amount, ClaimStep, ClientId, Engine, Rejection, SharedEngine, Transaction, TxId,
};
use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;

/// The largest Balance, in ten-thousandths.
const MAX_BALANCE: u64 = i64::MAX.unsigned_abs();

#[derive(Clone, Copy, Debug)]
enum Kind {
    Deposit,
    Withdrawal,
    Claim(ClaimStep),
}

#[derive(Clone, Copy, Debug)]
struct Row {
    kind: Kind,
    client: u16,
    tx: u32,
    /// In ten-thousandths. A claim does not use it.
    amount: u64,
}

impl Row {
    fn transaction(self) -> Transaction {
        let (client, tx) = (ClientId(self.client), TxId(self.tx));
        match self.kind {
            Kind::Deposit => Transaction::Deposit { client, tx, amount: amount(self.amount) },
            Kind::Withdrawal => Transaction::Withdrawal { client, tx, amount: amount(self.amount) },
            Kind::Claim(step) => Transaction::Claim { client, tx, step },
        }
    }
}

fn amount(units: u64) -> Amount {
    let text = format!("{}.{:04}", units / 10_000, units % 10_000);
    text.parse().expect("every u64 is a valid Amount")
}

fn units(money: impl Display) -> i128 {
    money.to_string().replace('.', "").parse().expect("money is printed with four decimals")
}

/// Half of the histories have small amounts, and the others are close to the limits. With both in
/// one history, a big deposit would make most later ones overflow.
fn history() -> impl Strategy<Value = Vec<Row>> {
    let small = || 0..=100_000_u64;
    let near_the_limits = prop_oneof![
        1 => small(),
        6 => Just(MAX_BALANCE),
        1 => Just(MAX_BALANCE / 2),
        1 => MAX_BALANCE..=u64::MAX,
    ];
    prop_oneof![rows(small()), rows(near_the_limits)]
}

fn rows(amount: impl Strategy<Value = u64>) -> impl Strategy<Value = Vec<Row>> {
    // The simple kinds come first, because a failing history shrinks towards them.
    let kind = prop_oneof![
        4 => Just(Kind::Deposit),
        4 => Just(Kind::Withdrawal),
        4 => Just(Kind::Claim(ClaimStep::Dispute)),
        2 => Just(Kind::Claim(ClaimStep::Resolve)),
        1 => Just(Kind::Claim(ClaimStep::Chargeback)),
    ];
    let row = (kind, 0..3_u16, 0..14_u32, 0..10_u8, amount);
    let row = row.prop_map(|(kind, owner, number, stray, amount)| {
        // Every ID belongs to one of three clients, so that most claims name the right one. With
        // random clients, a chargeback was accepted in only 3 of 100 histories.
        let tx = number * 3 + u32::from(owner);
        let client = if stray == 9 { (owner + 1) % 3 } else { owner };
        Row { kind, client, tx, amount }
    });
    prop::collection::vec(row, 1..400)
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Balances {
    available: i128,
    held: i128,
    total: i128,
    locked: bool,
}

fn balances(engine: &Engine) -> BTreeMap<u16, Balances> {
    let read = |(client, account): (ClientId, &payments_engine::engine::Account)| {
        let balances = Balances {
            available: units(account.available()),
            held: units(account.held()),
            total: units(account.total()),
            locked: account.is_locked(),
        };
        (client.0, balances)
    };
    engine.accounts().map(read).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Normal,
    Disputed,
    ChargedBack,
}

struct Deposit {
    client: u16,
    amount: i128,
    state: State,
}

/// What the engine accepted so far.
#[derive(Default)]
struct Accepted {
    deposits: BTreeMap<u32, Deposit>,
    withdrawn: BTreeMap<u16, i128>,
}

impl Accepted {
    fn add(&mut self, row: Row) {
        let amount = i128::from(row.amount);
        match row.kind {
            Kind::Deposit => {
                let deposit = Deposit { client: row.client, amount, state: State::Normal };
                self.deposits.insert(row.tx, deposit);
            }
            Kind::Withdrawal => *self.withdrawn.entry(row.client).or_default() += amount,
            Kind::Claim(step) => {
                if let Some(deposit) = self.deposits.get_mut(&row.tx) {
                    deposit.state = match step {
                        ClaimStep::Dispute => State::Disputed,
                        ClaimStep::Resolve => State::Normal,
                        ClaimStep::Chargeback => State::ChargedBack,
                    };
                }
            }
        }
    }

    fn deposits_of(&self, client: u16) -> impl Iterator<Item = &Deposit> {
        self.deposits.values().filter(move |deposit| deposit.client == client)
    }

    fn sum_in_state(&self, client: u16, state: State) -> i128 {
        self.deposits_of(client).filter(|d| d.state == state).map(|d| d.amount).sum()
    }
}

/// One row, and everything around it.
struct Step<'a> {
    row: Row,
    result: Result<(), Rejection>,
    before: &'a BTreeMap<u16, Balances>,
    after: &'a BTreeMap<u16, Balances>,
    /// Includes this row, if it was accepted.
    accepted: &'a Accepted,
}

fn check_after_every_row(
    rows: Vec<Row>,
    check: impl Fn(Step<'_>) -> TestCaseResult,
) -> TestCaseResult {
    let mut engine = Engine::default();
    let mut accepted = Accepted::default();
    let mut before = balances(&engine);
    for row in rows {
        let result = engine.apply(row.transaction());
        if result.is_ok() {
            accepted.add(row);
        }
        let after = balances(&engine);
        check(Step { row, result, before: &before, after: &after, accepted: &accepted })?;
        before = after;
    }
    Ok(())
}

proptest! {
    #[test]
    fn i1_total_is_available_plus_held(rows in history()) {
        check_after_every_row(rows, |step| {
            for account in step.after.values() {
                prop_assert_eq!(account.total, account.available + account.held);
            }
            Ok(())
        })?;
    }

    #[test]
    fn i2_held_is_the_sum_of_disputed_deposits(rows in history()) {
        check_after_every_row(rows, |step| {
            for (client, account) in step.after {
                let disputed = step.accepted.sum_in_state(*client, State::Disputed);
                prop_assert_eq!(account.held, disputed);
            }
            Ok(())
        })?;
    }

    #[test]
    fn i3_total_follows_from_the_accepted_rows(rows in history()) {
        check_after_every_row(rows, |step| {
            for (client, account) in step.after {
                let deposited: i128 = step.accepted.deposits_of(*client).map(|d| d.amount).sum();
                let withdrawn = step.accepted.withdrawn.get(client).copied().unwrap_or_default();
                let charged_back = step.accepted.sum_in_state(*client, State::ChargedBack);
                prop_assert_eq!(account.total, deposited - withdrawn - charged_back);
            }
            Ok(())
        })?;
    }

    #[test]
    fn i4_locked_exactly_after_a_chargeback(rows in history()) {
        check_after_every_row(rows, |step| {
            for (client, account) in step.after {
                let mut deposits = step.accepted.deposits_of(*client);
                let charged_back = deposits.any(|d| d.state == State::ChargedBack);
                prop_assert_eq!(account.locked, charged_back);
            }
            Ok(())
        })?;
    }

    #[test]
    fn i5_unlocked_total_is_never_negative(rows in history()) {
        check_after_every_row(rows, |step| {
            for account in step.after.values() {
                prop_assert!(account.locked || account.total >= 0);
            }
            Ok(())
        })?;
    }

    #[test]
    fn i6_open_dispute_can_always_be_closed(rows in history()) {
        check_after_every_row(rows, |step| {
            let closes = match step.row.kind {
                Kind::Claim(ClaimStep::Resolve | ClaimStep::Chargeback) => true,
                Kind::Claim(ClaimStep::Dispute) | Kind::Deposit | Kind::Withdrawal => false,
            };
            // A row with an error did not change the state, so this is also the state before it.
            let still_open = step.accepted.deposits.get(&step.row.tx).is_some_and(|deposit| {
                deposit.client == step.row.client && deposit.state == State::Disputed
            });
            prop_assert!(!(closes && still_open), "{:?}", step.result);
            Ok(())
        })?;
    }

    #[test]
    fn i10_row_changes_only_its_client(rows in history()) {
        check_after_every_row(rows, |step| {
            let others = |accounts: &BTreeMap<u16, Balances>| {
                let mut accounts = accounts.clone();
                accounts.remove(&step.row.client);
                accounts
            };
            prop_assert_eq!(others(step.before), others(step.after));
            Ok(())
        })?;
    }

    #[test]
    fn error_changes_no_balance(rows in history()) {
        check_after_every_row(rows, |step| {
            if step.result.is_err() {
                // The row can create its client, with an empty account.
                let account = |accounts: &BTreeMap<u16, Balances>| {
                    accounts.get(&step.row.client).cloned().unwrap_or_default()
                };
                prop_assert_eq!(account(step.before), account(step.after));
            }
            Ok(())
        })?;
    }

    /// One row at a time. The loom tests run rows at the same time.
    #[test]
    fn shared_engine_gives_the_same_as_engine(rows in history()) {
        let (mut engine, shared) = (Engine::default(), SharedEngine::default());
        for row in rows {
            let expected = engine.apply(row.transaction());
            prop_assert_eq!(shared.apply(row.transaction()), expected, "{:?}", row);
        }
        let accounts = engine.accounts().map(|(client, account)| (client, account.clone()));
        prop_assert_eq!(shared.balances(), accounts.collect::<Vec<_>>());
    }
}
