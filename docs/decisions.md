# Decisions

Why the rules and the design in [design.md](design.md) are the way they are.

How we choose: if the task is clear, we follow it. If not, we do what a bank would do. If that is not clear either, we change nothing and report it.

## Assumptions

Here the task can be read in another way, and that reading gives a different output.

### D1. Only deposits can be disputed (R6)
- **Why:** a dispute holds money that is in the account. After a withdrawal, that money has already left.
- **Considered:** the same steps as for a deposit. With 100 in and 30 out, a chargeback of the withdrawal would leave 40, so the client pays the 30 twice. Also considered: holding a credit of 30 for the client. That raises the total at the dispute, and a dispute must not change it.
- **Cost:** a real claim about a withdrawal has no effect here except a report. A real system would give it its own process: look into the claim, perhaps credit the client for that time, and then keep the credit or take it back.

### D2. A locked account still accepts claims (R9)
- **Why:** the lock stops the client from moving money. The partner must still be able to finish open disputes and send late claims for older deposits.
- **Considered:** refusing everything. Then held money is stuck forever. Also considered: finishing open disputes but refusing new ones. Then a late claim is lost.
- **Cost:** the balances of a locked account can still change.

### D3. A claim does not create a client (R11)
- **Why:** it can only work on a deposit that exists, so for a new client it is an error. A typo should not open an account.
- **Considered:** creating a client for every valid row, or only for accepted rows.
- **Cost:** a client that only appears in claims is missing in the output. The other reading would show it with zeros.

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
- **Cost:** if a dispute overflows, its chargeback is ignored too, and the account stays open. This needs amounts of more than 900 trillion.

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
- **Also:** a `\r` alone counts as a line break. It has no place in a value, and one kind of line end keeps the line numbers simple.
- **Considered:** finding only quotes that are never closed. That misses two stray quotes that close each other and hide the rows between them. Turning quotes off, which refuses valid files.
- **Cost:** a valid file with a note over several lines is refused. So is a file that uses only `\r` as its line end, which is a very old format. The hidden text is in memory before we can stop, and the library has no limit for it.

### D13. Never guess a value (P2, P8, P9)
- **Why:** rounding or cutting an amount changes money. Zeros after the fourth decimal change nothing, so they are fine.
- **Considered:** rounding, and accepting signs, exponents or capital letters.
- **Cost:** some rows that a person would understand are bad rows.

### D14. Invalid UTF-8 makes the whole row bad (P10)
- **Why:** one rule for all columns is simpler to explain.
- **Considered:** accepting it in columns we do not use.
- **Cost:** a payment can be skipped because of a broken note.

### D15. We work out the line numbers ourselves (P13)
- **Why:** the position from the CSV library (`csv` 1.4.0) is wrong for us after blank lines and with Windows line endings. So we tell it that only `\n` ends a row, and add one `\n` after the input. Then every row has an end, and its line is the one before the reader's position. We know this from the source of the library, and the P13 tests confirm it.
- **Considered:** using the position as it is. Reporting the number of the row instead of the line. Splitting the lines ourselves, which is more code.
- **Cost:** we must remove the `\r` of a Windows line ending ourselves.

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

## Design

### D20. A pure engine, with a thin reader around it
- **Why:** the money rules can be read and tested without CSV, and the input rules without money. The same engine can be used in a server later.
- **Considered:** one straight program, which is shorter but mixes the rules. Workers split by client, which use more cores but need queues, and still one shared check of the IDs. Several crates, but modules are enough here.
- **Cost:** a few more files, and one engine uses one core.
- **For a server:** if many streams carry payments for the same clients, they must share the accounts. That can be one engine for all, or the clients split over several engines, with one shared check of the IDs (R10). This structure allows both, but a server needs new rules for a stream that breaks, for a restart, and for the size of a row. We decide them when we design a server.

### D21. One map with one record for each used ID
- **Why:** one lookup answers if the ID is used, if it is a deposit, and in which state. Two structures could disagree.
- **Considered:** reading the file twice and keeping only disputed deposits. That needs the least memory, but does not work for a pipe or a stream.
- **Cost:** memory grows with the number of used IDs. Measured on an Apple M4 with 24 GB and macOS, with `--release`, three runs for each file:

  | Rows | File | Time | Memory at the peak |
  |---|---|---|---|
  | 10 million | 285 MB | 2.0 s | 0.84 GB |
  | 10 million, 1 million of them refused | 289 MB | 3.8 s | 0.84 GB |
  | 100 million | 2.95 GB | 24 s | 6.7 GB |

- **Why the peak is so high:** the finished map for 100 million rows needs only 3.4 GB (calculated, 25 bytes for each place in the table). But a full map moves to a new table of twice the size, and on macOS the older tables still count. With a map that had its full size from the start, the peak for 10 million rows was 0.42 GB. We don't do that, because we don't know the number of rows before we read them. Other systems may give the memory back earlier. We did not measure that.
- **How we measured:** see [the end of this file](#how-we-measured-the-big-files).
- **For much bigger files:** first, a map only for deposits and a set of bits for the other used IDs. After that, deposits on disk. Both change only the inside of `Engine`. There is no storage trait until there is a second storage.

### D22. Two money types on whole numbers (R12, P9)
- **Why:** an Amount cannot be negative, but available can. With two types, the compiler does not let us mix them up. Total is computed, so it cannot disagree with its parts. We still check that it fits, because otherwise held money could get stuck: a later resolve would overflow.
- **Considered:** a decimal library. We need only four decimals and very strict reading, so it adds more than it saves. One signed type for everything, which allows negative amounts.
- **Cost:** we read and print amounts ourselves. There are two limits to explain. The type of held allows more than a Balance, so it must never be converted to one.

### D23. Two libraries: `csv` and `thiserror`
- **Why:** `csv` handles quotes and commas, and `thiserror` keeps the error types short.
- **Considered:** `serde` to match the columns. With it, `csv` reads `0x10` and `+1` as valid numbers, and a missing column can look like an empty amount. We must check the header and read every field ourselves anyway.
- **Cost:** a little code to find the columns.

### D24. One match for all claim steps (R8)
- **Why:** the money moves and the next state is chosen in the same place, so they cannot get out of step. There is no catch-all arm, so the compiler asks about every pair when we add a state.
- **Considered:** a separate type for each state. The state and the step both come from data while the program runs, so we would need a match anyway.
- **Cost:** some of the nine arms look alike. The engine must still store the returned state.

## Known risks

- **After a skipped row, later rows of that client may be decided on a wrong balance.** For example, a withdrawal is refused because the deposit before it was a bad row. The fix is to correct the row in its place and run the whole file again. This is safe, because every run starts from zero.
- **A file that was cut short can look complete.** `deposit,1,3,50` cut to `deposit,1,3,5` is a valid row. A cut that leaves a bad row is only reported as a bad row. We cannot detect this from the file alone.
- **Two unusual outputs lose the balances or the reports without an error (E5, E7).** If stdout or stderr is closed from the start (`>&-` or `2>&-`), Rust opens `/dev/null` in its place. If it is open only for reading (`1< file` or `2< file`), Rust ignores the error. In all these cases the exit code is 0. A closed pipe is found.
- **Text after a closing quote is joined to the value (P12).** The CSV library reads `"5"0` as 50, without a report. This can change an amount, but also a client or a transaction ID: `"3"4` is client 34. A correct CSV file never has text there.

## How we measured the big files

For the numbers in D21, `/usr/bin/time -l` shows the time ("real") and the memory ("peak memory footprint"). This command writes the file with 10 million rows. For the refused rows, the amount of the withdrawals was `9999999` instead of `1.5`.

```sh
awk -v rows=10000000 'BEGIN {
  print "type,client,tx,amount"
  for (n = 1; n <= rows; n++) {
    type = "deposit"; tx = n; amount = n % 1000 ".25"
    if (n % 10 == 7) { type = "withdrawal"; amount = "1.5" }
    if (n % 100 == 50) { type = "dispute"; tx = n - 1; amount = "" }
    if (n % 100 == 51) { type = "resolve"; tx = n - 2; amount = "" }
    print type "," tx * 7919 % 65536 "," tx "," amount
  }
}' > big.csv
```
