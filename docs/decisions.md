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
- **For a server:** if many streams carry payments for the same clients, they must share the accounts. That can be one engine for all, or the clients split over several engines, with one shared check of the IDs (R10). This structure allows both, but a server needs new rules for a stream that breaks, for a restart, and for the size of a row. The bonus server decides them in D25 to D30.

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
- **For the server:** it needs more, but only behind a feature. See D30.

### D24. One match for all claim steps (R8)
- **Why:** the money moves and the next state is chosen in the same place, so they cannot get out of step. There is no catch-all arm, so the compiler asks about every pair when we add a state.
- **Considered:** a separate type for each state. The state and the step both come from data while the program runs, so we would need a match anyway.
- **Cost:** some of the nine arms look alike. The engine must still store the returned state.

## Server

A bonus. The rules are in the "Server" section of [design.md](design.md).

### D25. One node, in memory, rows in arrival order
- **Why:** it is the smallest server that shows the real problem: many connections that change the same accounts at the same time.
- **Considered:** a fixed order between connections, for example with a number from the client on every row. That needs a longer protocol, and rows must wait for the ones before them. Storage on disk, which needs rules for a restart.
- **Cost:**
  - The same input gives the same output only inside one connection (I9). If a deposit comes on one connection and the withdrawal that needs it on another, the withdrawal is accepted or refused, depending on which arrives first.
  - A restart loses everything.
  - The used IDs grow for as long as the server runs (D21).
  - An answer can be lost when a connection breaks. A deposit or withdrawal can be sent again safely, because its ID is used (R10), but that answer does not say if the first one was accepted. A claim has no ID of its own: a dispute that is sent again after a resolve disputes again (R4).
  - Anyone who can connect can send rows. There is no login and no encryption.

### D26. One lock for each client, and the used IDs in 64 parts
- **Why:** two rows wait for each other only if they have the same client, or IDs in the same part. A client ID is a `u16`, so the accounts fit a fixed array. Then no shared structure changes when a client is created, and the order of the output is the order of the array. The account is locked first, so a row that waits for a busy client holds nothing.
- **Considered:**
  - One lock around `Engine`. This is the simplest and leaves the engine as it is, but only one core applies rows. We measured against it, see below. With many clients it is about 3 times slower in the server from 8 connections on. With one busy client it is about 10% faster, and we accept that.
  - One task that owns the engine, with a queue. The same, with a queue between every row and the engine.
  - The ID part first, then the account. Then the waiting rows of one busy client hold most ID parts, and every other client waits behind them.
  - A read-write lock. Every row writes, so it helps only two balances reports at once.
  - A lock for each used ID, or a concurrent map. That needs another library.
- **Cost:**
  - A second ledger next to `Engine`, although both call the same checks.
  - The order of the locks must be kept, and the compiler does not check it. See D27.
  - The slots need about 2 MB, also for a server without clients (calculated, not measured).
  - `balances` takes 65,536 locks, and the rows wait during that time.
  - The lock of the standard library is not fair. A balances report can wait for a busy account while it holds the accounts below it.
  - 64 parts is a guess until we measure.
- **Measured** against one lock around `Engine`, in thousands of rows per second. Each number is the middle one of three runs. The three were never more than 13% apart.

  The ledgers alone, 8 threads, 8 million rows, no network:

  | Load | Lock for each client | One lock |
  |---|---|---|
  | 50,000 clients | 36,530 | 4,972 |
  | one busy client | 5,529 | 6,861 |

  The real server in release mode, 1.2 million rows over all connections:

  | Connections | 50,000 clients: lock for each client | 50,000 clients: one lock | One busy client: lock for each client | One busy client: one lock |
  |---|---|---|---|---|
  | 1 | 4,167 | 3,859 | 4,511 | 4,494 |
  | 8 | 5,405 | 1,600 | 1,754 | 1,923 |
  | 100 | 5,195 | 1,821 | 1,775 | 2,007 |
  | 1000 | 5,106 | 1,810 | 1,762 | 2,014 |

  - With 50,000 clients, each connection has mostly its own clients, so this is the best case for our locks. One busy client is the worst case. Real traffic is somewhere between them.
  - How: `examples/load.rs`, with the two commands at its top. Every group of rows is a deposit, its dispute, its resolve and a withdrawal. Each connection sends all its rows without waiting and reads the answers at the same time. Every run starts a new server, checks that every answer is `ok`, and compares the balances at the end with the expected ones, so no row was lost.
  - The server with one lock is not in the repo. For it we built a copy of the code in which the server's ledger was a `Mutex<Engine>` with the same two functions, `apply` and `balances`, and nothing else was changed. The load program started that program in place of ours.
  - Machine: Apple M4, 10 cores, 24 GB, macOS, Rust 1.100.1. The load and the server share the cores, so the server numbers are too low for both, and they say more about the difference than about the speed.

### D27. A model for the lock design, and loom for the code
- **Why:** a mistake in the lock order shows only in a rare interleaving, and a normal test almost never meets it. The model tries every interleaving of the design, and loom tries every interleaving of the real code for a few threads. `Engine` says what the right result is.
- **Considered:** review alone. Tests with many threads and many runs, which find such a bug only by luck and cannot repeat it.
- **Cost:** the model is a second description, and can differ from the code. So we break the model and the code in the same ways, and both must fail. The model needs Java and is run by hand. loom is one more library for tests, and its tests need their own build and a ledger with only two slots.

### D28. A connection is read like a file, one line at a time
- **Why:** the P rules stay the same, so a client can send a file as it is.
  - Each connection has its own header, because a file has one, and its columns may be in any order (P1).
  - An accepted row is answered with `ok`, without a line number: the answers come in the order of the rows. A skipped row has the line number as today, so a client can look only for those.
  - Answers are collected. One write for every row costs more than the row itself.
  - `balances` ends with an empty line, because the client must know where the answer ends, and no line of the output is empty.
  - A line has at most 1024 bytes. An open quote is otherwise read into memory without a limit (D12), and on a socket anyone can send one. A valid row is much shorter.
  - A last line without a line end is not applied. A connection that breaks can cut an amount short, which a file on disk rarely does.
  - A stop error closes only its connection. The other clients did nothing wrong.
  - Each connection has one CSV reader and gives it one line at a time. The code that reads a row is the same as for a file. A new reader for every line would be simpler, but it took about 9,100 ns for a row, and this takes about 92 ns. We measured that once, with 2 million rows.
- **Considered:** a fixed header. A line number in every answer. Skipping a line that is too long instead of closing, but after an open quote we cannot know where the next row starts.
- **Cost:** a client that sends many rows without reading the answers blocks itself, until the timeout closes it. Rows before a stop error stay applied, so the client must read the answers to know how far it got. A file without a last line end gets an error for its last row.

### D29. Limits for a connection and for the stop
- **Why:**
  - 1000 connections: each one needs memory and a file handle. A full server does not accept, so new clients wait and are not refused.
  - 30 seconds: without a timeout, a silent client keeps one of the 1000 places forever. The same holds for a client that does not take its answers. The time counts until a complete line, so one byte now and then does not keep a place.
  - Ctrl-C lets every connection finish what it has read, so no client gets half an answer. The limit of 5 seconds is there because one stuck client must not keep the server alive.
  - A panic stops the whole server. A panic under a lock can leave a balance half changed, and a wrong balance is worse than a server that is down (as in D8).
- **Considered:** refusing a connection when the server is full, which a client must then handle. Closing only the connection that panicked, which keeps a balance that may be wrong.
- **Cost:** the answers of a connection are limited to 8 KiB, but the copy of the accounts for `balances` is not. It is about 2 MB with every client, and it lives until its report is sent, so 1000 slow connections can need 2 GB. We accept that. A limit for reports at the same time would let slow clients make the others wait. A client that needs more than 30 seconds for one line is closed. Any panic stops the server, also one that held no lock. The numbers 1000, 30 and 5 are fixed and not measured.

### D30. `tokio` and `tower`, only behind a feature, and a second program
- **Why:** the file command must stay exactly the same. It is the default program, and without the feature `server` the build has the same two libraries as before. `tokio` gives many connections on a few threads, the timeouts and the stop signal. We use its `macros` feature for `select!`, which is easier to read than the same code by hand. `tower` limits the number of connections. It keeps the limit apart from the connection code, and its `ready` is just what the server needs before it accepts. More layers can be added later.
- **Considered:** threads of the standard library. That needs no new library, and the reader blocks anyway, but timeouts and the stop are harder, and 1000 connections are 1000 threads. A semaphore of `tokio` for the limit. For the limit alone that would be enough, with less code and one library less.
- **Cost:** many more packages in `Cargo.lock`. `tokio` needs exactly our oldest Rust version, so a later `tokio` can force us to raise it. Every check runs twice, with and without the feature.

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
