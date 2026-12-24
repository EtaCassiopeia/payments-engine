use super::{Account, Amount, ClaimStep, ClientId, Rejection};

/// What we must remember about an accepted deposit, so that it can be disputed.
pub(super) struct Deposit {
    pub(super) client: ClientId,
    pub(super) amount: Amount,
    pub(super) state: DepositState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use = "store the new state, because the money has already moved"]
pub(super) enum DepositState {
    Normal,
    Disputed,
    ChargedBack,
}

/// Moves the money and returns the next state. An error means that nothing changed.
///
/// Every pair is written out, so that the compiler asks about each one when we add a state.
pub(super) fn apply_step(
    state: DepositState,
    step: ClaimStep,
    amount: Amount,
    account: &mut Account,
) -> Result<DepositState, Rejection> {
    use {ClaimStep::*, DepositState::*};

    match (state, step) {
        (Normal, Dispute) => account.hold(amount).map(|()| Disputed),
        (Normal, Resolve | Chargeback) => Err(Rejection::NotDisputed),
        (Disputed, Dispute) => Err(Rejection::AlreadyDisputed),
        (Disputed, Resolve) => account.release(amount).map(|()| Normal),
        (Disputed, Chargeback) => account.charge_back(amount).map(|()| ChargedBack),
        (ChargedBack, Dispute | Resolve | Chargeback) => Err(Rejection::ChargedBack),
    }
}

#[cfg(test)]
mod tests {
    use super::ClaimStep::*;
    use super::*;

    const MAX_BALANCE: &str = "922337203685477.5807";

    fn amount(text: &str) -> Amount {
        text.parse().unwrap()
    }

    /// An account with this money in it, put there by a deposit.
    fn account_with(deposit: &str) -> Account {
        let mut account = Account::default();
        account.deposit(amount(deposit)).unwrap();
        account
    }

    /// Runs steps that must all be accepted, on a deposit that starts as `Normal`.
    fn run(account: &mut Account, deposit: &str, steps: &[ClaimStep]) -> DepositState {
        steps.iter().fold(DepositState::Normal, |state, step| {
            apply_step(state, *step, amount(deposit), account).unwrap()
        })
    }

    /// available / held / total
    fn balances(account: &Account) -> String {
        format!("{} / {} / {}", account.available(), account.held(), account.total())
    }

    #[test]
    fn r3_dispute_moves_available_to_held() {
        let mut account = account_with("5");
        assert_eq!(run(&mut account, "5", &[Dispute]), DepositState::Disputed);
        assert_eq!(balances(&account), "0.0000 / 5.0000 / 5.0000");
    }

    #[test]
    fn r3_dispute_can_make_available_negative() {
        let mut account = account_with("100");
        account.withdraw(amount("80")).unwrap();
        assert_eq!(run(&mut account, "100", &[Dispute]), DepositState::Disputed);
        assert_eq!(balances(&account), "-80.0000 / 100.0000 / 20.0000");
    }

    #[test]
    fn r4_resolve_moves_held_to_available() {
        let mut account = account_with("5");
        assert_eq!(run(&mut account, "5", &[Dispute, Resolve]), DepositState::Normal);
        assert_eq!(balances(&account), "5.0000 / 0.0000 / 5.0000");
    }

    #[test]
    fn r4_resolved_deposit_can_be_disputed_again() {
        let mut account = account_with("5");
        assert_eq!(run(&mut account, "5", &[Dispute, Resolve, Dispute]), DepositState::Disputed);
        assert_eq!(balances(&account), "0.0000 / 5.0000 / 5.0000");
    }

    #[test]
    fn r5_chargeback_takes_held_and_locks() {
        let mut account = account_with("100");
        account.withdraw(amount("80")).unwrap();
        assert_eq!(run(&mut account, "100", &[Dispute, Chargeback]), DepositState::ChargedBack);
        assert_eq!(balances(&account), "-80.0000 / 0.0000 / -80.0000");
        assert!(account.is_locked());
    }

    #[test]
    fn r8_every_pair_of_state_and_step() {
        // A deposit of 5 next to 10 of other money.
        let normal = ("15.0000 / 0.0000 / 15.0000", false);
        let disputed = ("10.0000 / 5.0000 / 15.0000", false);
        let charged_back = ("10.0000 / 0.0000 / 10.0000", true);

        let to_normal: &[ClaimStep] = &[];
        let to_disputed: &[ClaimStep] = &[Dispute];
        let to_charged_back: &[ClaimStep] = &[Dispute, Chargeback];

        let cases = [
            (to_normal, Dispute, Ok(DepositState::Disputed), disputed),
            (to_normal, Resolve, Err(Rejection::NotDisputed), normal),
            (to_normal, Chargeback, Err(Rejection::NotDisputed), normal),
            (to_disputed, Dispute, Err(Rejection::AlreadyDisputed), disputed),
            (to_disputed, Resolve, Ok(DepositState::Normal), normal),
            (to_disputed, Chargeback, Ok(DepositState::ChargedBack), charged_back),
            (to_charged_back, Dispute, Err(Rejection::ChargedBack), charged_back),
            (to_charged_back, Resolve, Err(Rejection::ChargedBack), charged_back),
            (to_charged_back, Chargeback, Err(Rejection::ChargedBack), charged_back),
        ];
        for (number, (before, step, result, (money, locked))) in cases.into_iter().enumerate() {
            let mut account = account_with("15");
            let state = run(&mut account, "5", before);
            assert_eq!(apply_step(state, step, amount("5"), &mut account), result, "{number}");
            assert_eq!(balances(&account), money, "{number}");
            assert_eq!(account.is_locked(), locked, "{number}");
        }
    }

    #[test]
    fn r12_dispute_is_ignored_when_available_overflows() {
        let mut account = Account::default();
        for _ in 0..2 {
            account.deposit(amount(MAX_BALANCE)).unwrap();
            account.withdraw(amount(MAX_BALANCE)).unwrap();
        }
        assert_eq!(run(&mut account, MAX_BALANCE, &[Dispute]), DepositState::Disputed);
        let before = balances(&account);

        let second = apply_step(DepositState::Normal, Dispute, amount(MAX_BALANCE), &mut account);
        assert_eq!(second, Err(Rejection::Overflow));
        assert_eq!(balances(&account), before);
    }
}
