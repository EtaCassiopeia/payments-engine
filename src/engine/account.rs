use super::{Amount, Balance, Rejection};

/// The money of one client. An error from a change means that nothing changed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Account {
    available: Balance,
    held: Amount,
    locked: bool,
}

impl Account {
    pub fn available(&self) -> Balance {
        self.available
    }

    pub fn held(&self) -> Amount {
        self.held
    }

    pub fn total(&self) -> Balance {
        self.available.checked_add(self.held).expect("`update` checks that total fits")
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    pub(super) fn deposit(&mut self, amount: Amount) -> Result<(), Rejection> {
        self.check_lock()?;
        self.update(self.available.checked_add(amount), Some(self.held))
    }

    pub(super) fn withdraw(&mut self, amount: Amount) -> Result<(), Rejection> {
        self.check_lock()?;
        if !self.available.covers(amount) {
            return Err(Rejection::InsufficientFunds);
        }
        self.update(self.available.checked_sub(amount), Some(self.held))
    }

    // The next three do not check the lock: a locked account still accepts claims.

    pub(super) fn hold(&mut self, amount: Amount) -> Result<(), Rejection> {
        self.update(self.available.checked_sub(amount), self.held.checked_add(amount))
    }

    pub(super) fn release(&mut self, amount: Amount) -> Result<(), Rejection> {
        self.update(self.available.checked_add(amount), self.held.checked_sub(amount))
    }

    pub(super) fn charge_back(&mut self, amount: Amount) -> Result<(), Rejection> {
        self.update(Some(self.available), self.held.checked_sub(amount))?;
        self.locked = true;
        Ok(())
    }

    fn check_lock(&self) -> Result<(), Rejection> {
        if self.locked { Err(Rejection::AccountLocked) } else { Ok(()) }
    }

    /// The only place that changes the money. `None` means that a new value does not fit.
    fn update(
        &mut self,
        available: Option<Balance>,
        held: Option<Amount>,
    ) -> Result<(), Rejection> {
        let (Some(available), Some(held)) = (available, held) else {
            return Err(Rejection::Overflow);
        };
        // Total is not stored, but if it does not fit, a later resolve could not give back the
        // held money.
        if available.checked_add(held).is_none() {
            return Err(Rejection::Overflow);
        }
        self.available = available;
        self.held = held;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Rejection::*;
    use super::*;

    const MAX_BALANCE: &str = "922337203685477.5807";
    const MAX_AMOUNT: &str = "1844674407370955.1615";

    fn amount(text: &str) -> Amount {
        text.parse().unwrap()
    }

    fn balance(text: &str) -> Balance {
        match text.strip_prefix('-') {
            Some(positive) => Balance::default().checked_sub(amount(positive)).unwrap(),
            None => Balance::default().checked_add(amount(text)).unwrap(),
        }
    }

    fn account_with(available: &str, held: &str) -> Account {
        Account { available: balance(available), held: amount(held), locked: false }
    }

    #[test]
    fn r1_deposit_adds_to_available_and_total() {
        let mut account = Account::default();
        assert_eq!(account.deposit(amount("5")), Ok(()));
        assert_eq!(account, account_with("5", "0"));
        assert_eq!(account.total(), balance("5"));

        let mut in_debt = account_with("-80", "100");
        assert_eq!(in_debt.deposit(amount("50")), Ok(()));
        assert_eq!(in_debt, account_with("-30", "100"));
        assert_eq!(in_debt.total(), balance("70"));
    }

    #[test]
    fn r2_withdrawal_takes_from_available_and_total() {
        let mut account = account_with("100", "10");
        assert_eq!(account.withdraw(amount("30")), Ok(()));
        assert_eq!(account, account_with("70", "10"));
        assert_eq!(account.total(), balance("80"));
    }

    #[test]
    fn r2_withdrawal_of_everything_is_accepted() {
        let mut account = account_with("100", "0");
        assert_eq!(account.withdraw(amount("100")), Ok(()));
        assert_eq!(account, account_with("0", "0"));
    }

    #[test]
    fn r2_withdrawal_above_available_is_refused() {
        let mut account = account_with("20", "0");
        assert_eq!(account.withdraw(amount("20.0001")), Err(InsufficientFunds));
        assert_eq!(account, account_with("20", "0"));
    }

    #[test]
    fn r2_held_money_cannot_be_withdrawn() {
        let mut account = account_with("20", "100");
        assert_eq!(account.withdraw(amount("50")), Err(InsufficientFunds));
        assert_eq!(account, account_with("20", "100"));
    }

    #[test]
    fn r2_withdrawal_while_available_is_negative_is_refused() {
        for withdrawal in ["10", "0"] {
            let mut account = account_with("-80", "100");
            assert_eq!(account.withdraw(amount(withdrawal)), Err(InsufficientFunds));
            assert_eq!(account, account_with("-80", "100"));
        }
    }

    #[test]
    fn r2_huge_withdrawal_is_low_funds_not_overflow() {
        for available in ["5", "-5"] {
            let mut account = account_with(available, "10");
            assert_eq!(account.withdraw(amount(MAX_AMOUNT)), Err(InsufficientFunds));
            assert_eq!(account, account_with(available, "10"));
        }
    }

    #[test]
    fn r9_locked_account_refuses_deposit_and_withdrawal() {
        let mut account = Account { locked: true, ..account_with("5", "10") };
        assert_eq!(account.deposit(amount("1")), Err(AccountLocked));
        assert_eq!(account.withdraw(amount("1")), Err(AccountLocked));
        assert_eq!(account, Account { locked: true, ..account_with("5", "10") });
    }

    #[test]
    fn r9_lock_is_checked_before_the_funds() {
        let mut account = Account { locked: true, ..account_with("5", "10") };
        assert_eq!(account.withdraw(amount("6")), Err(AccountLocked));
        assert_eq!(account.deposit(amount(MAX_AMOUNT)), Err(AccountLocked));
    }

    #[test]
    fn r12_deposit_is_refused_when_only_total_overflows() {
        let mut account = account_with("0", MAX_BALANCE);
        assert_eq!(account.deposit(amount("0.0001")), Err(Overflow));
    }

    #[test]
    fn r12_deposit_above_balance_limit_is_refused() {
        let mut account = Account::default();
        assert_eq!(account.deposit(amount("922337203685477.5808")), Err(Overflow));
        assert_eq!(account.deposit(amount(MAX_AMOUNT)), Err(Overflow));
        assert_eq!(account.deposit(amount(MAX_BALANCE)), Ok(()));
        assert_eq!(account, account_with(MAX_BALANCE, "0"));
    }

    #[test]
    fn r12_held_can_be_larger_than_a_balance() {
        let twice_max_balance = "1844674407370955.1614";
        let account = account_with(&format!("-{MAX_BALANCE}"), twice_max_balance);
        assert_eq!(account.total(), balance(MAX_BALANCE));
    }

    #[test]
    fn r12_overflow_changes_nothing() {
        for (available, held) in [("0", MAX_BALANCE), (MAX_BALANCE, "0"), ("-1", MAX_BALANCE)] {
            let mut account = account_with(available, held);
            assert_eq!(account.deposit(amount("2")), Err(Overflow));
            assert_eq!(account, account_with(available, held));
        }
    }

    #[test]
    fn r13_zero_deposit_is_accepted() {
        let mut account = account_with("5", "0");
        assert_eq!(account.deposit(amount("0")), Ok(()));
        assert_eq!(account, account_with("5", "0"));
    }
}

#[cfg(kani)]
pub(super) mod proofs {
    use super::*;

    /// Any account that `update` lets through.
    pub(in crate::engine) fn any_account() -> Account {
        let account = Account { available: kani::any(), held: kani::any(), locked: kani::any() };
        kani::assume(account.available.checked_add(account.held).is_some());
        account
    }

    /// Available, held and the lock. Also checks I1, and that the `expect` in `total` holds.
    pub(in crate::engine) fn numbers(account: &Account) -> (i128, i128, bool) {
        let (available, held) = (account.available().into(), account.held().into());
        assert_eq!(i128::from(account.total()), available + held);
        (available, held, account.is_locked())
    }

    pub(in crate::engine) fn fits_balance(units: i128) -> bool {
        i64::try_from(units).is_ok()
    }

    #[kani::proof]
    fn r1_deposit() {
        let (mut account, amount) = (any_account(), kani::any::<Amount>());
        let (available, held, locked) = numbers(&account);
        let new = available + i128::from(amount);

        let result = account.deposit(amount);
        if locked {
            assert_eq!(result, Err(Rejection::AccountLocked));
        } else if fits_balance(new) && fits_balance(new + held) {
            assert_eq!(result, Ok(()));
        } else {
            assert_eq!(result, Err(Rejection::Overflow));
        }
        let after = if result.is_ok() { new } else { available };
        assert_eq!(numbers(&account), (after, held, locked));
        kani::cover!(result.is_ok());
        kani::cover!(result == Err(Rejection::AccountLocked));
        kani::cover!(result == Err(Rejection::Overflow) && fits_balance(new), "only total");
    }

    #[kani::proof]
    fn r2_withdrawal() {
        let (mut account, amount) = (any_account(), kani::any::<Amount>());
        let (available, held, locked) = numbers(&account);
        let new = available - i128::from(amount);

        let result = account.withdraw(amount);
        if locked {
            assert_eq!(result, Err(Rejection::AccountLocked));
        } else if new >= 0 {
            assert_eq!(result, Ok(()));
        } else {
            assert_eq!(result, Err(Rejection::InsufficientFunds));
        }
        let after = if result.is_ok() { new } else { available };
        assert_eq!(numbers(&account), (after, held, locked));
        kani::cover!(result.is_ok());
        kani::cover!(result == Err(Rejection::AccountLocked));
        kani::cover!(result == Err(Rejection::InsufficientFunds));
    }
}
