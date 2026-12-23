# Decisions

Why the rules in [design.md](design.md) are the way they are.

How we choose: if the task is clear, we follow it. If not, we do what a bank would do. If that is not clear either, we change nothing and report it.

## Assumptions

Here the task can be read in another way, and that reading gives a different output.

### D1. Only deposits can be disputed (R6)
- **Why:** a dispute holds money that is in the account. After a withdrawal, that money has already left.
- **Considered:** the same steps as for a deposit. With 100 in and 30 out, a chargeback of the withdrawal would leave 40, so the client pays the 30 twice. Also considered: holding a credit of 30 for the client. That raises the total at the dispute, and a dispute must not change it.
- **Cost:** a real claim about a withdrawal has no effect here except a report. A real system would give it its own process: look into the claim, perhaps credit the client for that time, and then keep the credit or take it back.

### D2. A locked account still accepts dispute rows (R9)
- **Why:** the lock stops the client from moving money. The partner must still be able to finish open disputes and send late claims for older deposits.
- **Considered:** refusing everything. Then held money is stuck forever. Also considered: finishing open disputes but refusing new ones. Then a late claim is lost.
- **Cost:** the balances of a locked account can still change.

### D3. A dispute row does not create a client (R11)
- **Why:** it can only work on a deposit that exists, so for a new client it is an error. A typo should not open an account.
- **Considered:** creating a client for every valid row, or only for accepted rows.
- **Cost:** a client that only appears in dispute rows is missing in the output. The other reading would show it with zeros.

## Money

### D4. Available can go below zero (R3)
- **Why:** if the client has already spent the deposit, the client owes that money. We show the debt.
- **Considered:** ignoring the dispute, which lets the fraud succeed. Holding only what is left, which hides the loss.
- **Cost:** readers of the output must expect negative numbers.

### D5. A resolved deposit can be disputed again (R4, R8)
- **Why:** after a resolve, the deposit is back to normal. Only a chargeback is final.
- **Considered:** one dispute per deposit. Then a later real chargeback would be missed.
- **Cost:** the same deposit can be disputed without limit.

### D6. The client must match (R7)
- **Why:** a row for one client must not touch the money of another.
- **Considered:** trusting only the transaction ID, or only the client.
- **Cost:** a real dispute with a wrong client number is only reported.

### D7. An ID is used once, also by a refused row (R10, R11)
- **Why:** an ID names one request. If a refused withdrawal is sent again, it should not succeed later by accident. A repeated ID does not create a client, because if the ID is wrong, the client can be wrong too.
- **Considered:** not checking, so the same deposit could count twice. Leaving the ID free after a refusal.
- **Cost:** we remember every ID, also of withdrawals and refused rows. We read the file as a stream, but memory grows with the number of IDs.

### D8. On overflow, change nothing (R12)
- **Why:** a wrong balance is worse than a refused row.
- **Considered:** stopping the run, or using the largest possible value.
- **Cost:** if a dispute overflows, its chargeback is ignored too, and the account stays open. This needs extreme amounts.

### D9. Zero is a valid amount (R13)
- **Why:** it is a well-formed amount and does no harm. As a bad row, it would not create its client.
- **Considered:** treating it as a bad row, like a negative amount.
- **Cost:** a chargeback of a zero deposit locks an account without moving money.

## Input

### D10. Skip a bad row and go on (E1)
- **Why:** one bad payment should not stop the payments of everyone else.
- **Considered:** stopping at the first bad row. Skipping without a report.
- **Cost:** see the first known risk below. The exit code is 0, so somebody has to read stderr.

### D11. An extra value is a bad row (P6)
- **Why:** in `deposit,1,1,1,000.50` the amount would be read as 1. A silent change of an amount is worse than a bad row.
- **Considered:** ignoring all extra fields. Refusing blank ones too, but a comma at the end does no harm.
- **Cost:** a row with a harmless extra value is lost, but reported.

### D12. A line break inside a field stops the run (P11)
- **Why:** an open quote hides the rows after it, and the CSV library does not report it. No valid value of ours has a line break, so this is a simple sign that rows are hidden.
- **Considered:** finding only quotes that are never closed. That misses two stray quotes that close each other and hide the rows between them. Turning quotes off, which refuses valid files.
- **Cost:** a valid file with a note over several lines is refused. The hidden text is in memory before we can stop, and the library has no limit for it.

### D13. Never guess a value (P2, P8, P9)
- **Why:** rounding or cutting an amount changes money. Zeros after the fourth decimal change nothing, so they are fine.
- **Considered:** rounding, and accepting signs, exponents or capital letters.
- **Cost:** some rows that a person would understand are bad rows.

### D14. Invalid UTF-8 makes the whole row bad (P10)
- **Why:** one rule for all columns is simpler to explain.
- **Considered:** accepting it in columns we do not use.
- **Cost:** a payment can be skipped because of a broken note.

### D15. We correct the line numbers (P13)
- **Why:** the position from the CSV library (`csv` 1.4.0) is wrong for us after blank lines and with Windows line endings. We know this from its source, and tests must confirm it.
- **Considered:** using it as it is, or reporting the number of the row instead of the line.
- **Cost:** a little more code.

## Output

### D16. No balances from an incomplete run (E2, E3)
- **Why:** in a file, partial balances look the same as final ones.
- **Considered:** printing the balances so far with exit code 1.
- **Cost:** a read error at the end loses the whole run.

### D17. An empty file is not an error (E6)
- **Why:** no transactions means no accounts.
- **Considered:** treating it as a missing header.
- **Cost:** a failed export that made an empty file looks like success.

### D18. Fixed order and four decimals (I7, I8)
- **Why:** the output is easy to compare, and every amount has the same form.
- **Considered:** the shortest form, like `1.5`, and no fixed order.
- **Cost:** sorting at the end, which is small because there are at most 65,536 clients.

### D19. A lost report changes the exit code (E7)
- **Why:** the balances are still right, but without the reports nobody would notice the skipped rows.
- **Considered:** exit code 0, which hides the loss. Stopping without balances, which throws away a good result.
- **Cost:** exit code 1 does not always mean that there are no balances.

## Known risks

- **After a skipped row, later rows of that client may be decided on a wrong balance.** For example, a withdrawal is refused because the deposit before it was a bad row. The fix is to correct the row in its place and run the whole file again. This is safe, because every run starts from zero.
- **A file that was cut short can look complete.** `deposit,1,3,50` cut to `deposit,1,3,5` is a valid row. A cut that leaves a bad row is only reported as a bad row. We cannot detect this from the file alone.
- **An open quote in the last field of the last row, without a line end after it, is read as a normal value.** `deposit,1,3,"5` is read as 5. It hides no rows.
