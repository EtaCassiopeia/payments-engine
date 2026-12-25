# Tasks

In this order. The rules are in [design.md](design.md). Each part (1, 2, 3.1, 3.2 and so on) is reviewed alone, in at most 20 minutes.

Every part is done when its rules have tests, the three checks from `CLAUDE.md` pass, and its own "Done when" is true. A function is added in the part that first uses it, so there is no dead code.

## [x] 1. Project setup
- **Goal:** an empty library and an empty `main` that build, and tools that check our code rules here and in CI.
- **Rules:** none
- **Lints, all as errors:**
  - in the engine: no `as`, and no unchecked arithmetic (allowed in tests)
  - everywhere: no `unsafe`, no float arithmetic, no catch-all match on enums, and outside tests no `unwrap`, `panic!` or unchecked indexing
- **Also:** `rustfmt` with wide lines, the oldest Rust version that works, and an optimised dev profile that keeps the overflow checks.
- **CI:** format, Clippy and tests with stable Rust, and a build with exactly the oldest version, which is read from `Cargo.toml`. It uses `--locked` and has only read access.
- **Files:** `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `rustfmt.toml`, `.github/workflows/ci.yml`, `src/lib.rs`, `src/main.rs`, `src/engine/mod.rs`
- **Done when:** we broke every lint once and saw it fail, `x + y` in an engine test passes, and the version before the oldest one does not build.

## [x] 2. Money types
- **Goal:** read an amount strictly, and print amounts and balances. Add `thiserror`.
- **Rules:** P9, I8 (money)
- **Files:** `Cargo.toml`, `Cargo.lock`, `src/engine/mod.rs`, `src/engine/amount.rs`
- **Done when:** every spelling in the P9 tables gives the value or the reason written there, and both ends of a Balance print correctly.

## [x] 3. Deposits and withdrawals

### [x] 3.1 The account
- **Goal:** put money in and take it out, with checked arithmetic.
- **Rules:** R1, R2, R12 (deposit), R13 (zero is accepted)
- **Files:** `src/engine/mod.rs`, `amount.rs`, `account.rs`, `rejection.rs`
- **Done when:** a refused change leaves the account as it was, also at the limits. Until 3.2 uses the account, `mod.rs` expects the warning about unused functions.

### [x] 3.2 The engine
- **Goal:** apply deposits and withdrawals, and remember the used IDs.
- **Rules:** R10, R11 (without claims)
- **Files:** `src/engine/mod.rs`, `transaction.rs`, `ledger.rs`, `rejection.rs`
- **Done when:** tests where two checks fail at once show the right order.

## [x] 4. Claims

### [x] 4.1 The claim steps
- **Goal:** the one match on state and step, the money it moves, and the lock.
- **Rules:** R3, R4, R5, R8, R9 (deposits and withdrawals), R12 (dispute)
- **Files:** `src/engine/mod.rs`, `deposit.rs`, `account.rs`, `amount.rs`, `rejection.rs`, `transaction.rs`
- **Done when:** all nine pairs have a test, and an ignored step changes nothing. Until 4.2 uses the steps, `mod.rs` expects the warning about unused functions.

### [x] 4.2 Claims in the engine
- **Goal:** find the deposit, check the client, run the step and store the new state.
- **Rules:** R6, R7, R9 (claims), R10 and R11 (claims), R13 (chargeback)
- **Files:** `src/engine/mod.rs`, `ledger.rs`, `transaction.rs`, `deposit.rs`, `rejection.rs`
- **Done when:** whole sequences through `Engine` give the right balances, also on a locked account.

## [x] 5. CSV and the command

### [x] 5.1 Read rows
- **Goal:** check the header, and turn each row into a transaction or a bad row. Add `csv`.
- **Rules:** P1, P2, P3, P5, P6, P7, P8, P10, P12, P14, E3 (header), E6 (no rows)
- **Files:** `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/reader.rs`, `src/engine/transaction.rs`
- **Done when:** the order of the faults is tested, and the bad IDs and types from the design are refused.

### [x] 5.2 Lines and hidden rows
- **Goal:** right line numbers, and stop when a field contains a line break.
- **Rules:** P4, P11, P13
- **Files:** `src/reader.rs`, `docs/design.md`, `docs/decisions.md`
- **Done when:** the line numbers are right with blank lines, with `\r\n` and without a last line end. This confirms what we only read in the source of the library (D15).

### [x] 5.3 One run
- **Goal:** read, apply, report, and print the balances at the end.
- **Rules:** E1, E2, E5, E6, E7, I7, I8 (row format)
- **Files:** `src/batch.rs`, `src/lib.rs`, `docs/design.md`
- **Done when:** tests with a failing input, output and report stream give the right error.

### [x] 5.4 The command
- **Goal:** the argument, the file and the exit code, with sample files.
- **Rules:** E3 (file), E4, I9
- **Files:** `src/main.rs`, `tests/command.rs`, `tests/samples/`, `docs/decisions.md`
- **Done when:** the real program gives the expected output for every sample file.

## [x] 6. Property tests and the rules test

### [x] 6.1 Long histories
- **Goal:** random transactions, with the I rules checked after every one. Add `proptest`, only for tests.
- **Rules:** I1 to I6, I10
- **Files:** `Cargo.toml`, `Cargo.lock`, `tests/histories.rs`
- **Done when:** the histories often reach disputes, chargebacks and the limits. We count this once and look at the numbers.

### [x] 6.2 Odd input and the rules test
- **Goal:** random bytes and amounts, and a test that finds rules without a test.
- **Rules:** P9 and I8 with random amounts, and P11 with random files. The rules test covers all IDs.
- **Files:** `tests/input.rs`, `tests/rules.rs`
- **Done when:** the rules test fails if we remove a test or add a rule without one. We try both once.

## [x] 7. Proofs with Kani
- **Goal:** prove the money arithmetic and the claim steps for all values.
- **Rules:** R1 to R5, R8, R12, I1, I6
- **Files:** `Cargo.toml`, `src/engine/amount.rs`, `account.rs`, `deposit.rs`, `.github/workflows/ci.yml`
- **Done when:** `cargo kani` succeeds, and a proof fails if we break the check of total on purpose.

## [x] 8. Mutation tests
- **Goal:** find bugs that our tests would not notice.
- **Rules:** all
- **Files:** `.cargo/mutants.toml`, `.gitignore`, `src/batch.rs`, `tests/samples/`
- **Done when:** every missed change is caught by a new test, or we wrote down why it makes no difference.
- **Result:** of 91 changes, 83 are caught, 8 do not compile and none is missed. The tool does not change texts, so we changed each of the 30 messages by hand. Six were in no test, and now they are.

## [x] 9. Review

### [x] 9.1 Try to break it
- **Goal:** a fresh look at the whole code, with `/hostile-review`.
- **Rules:** all
- **Files:** what the findings need
- **Done when:** every real finding is fixed in its own commit with a test, or you decided to leave it. Each fix is reviewed alone.

### [x] 9.2 A big file
- **Goal:** measure time and memory, because D21 has only an estimate.
- **Rules:** none
- **Files:** `docs/decisions.md`
- **Done when:** D21 has measured numbers, and says how we got them.

## [x] 10. README
- **Goal:** a reader understands in a few minutes how to run it, what we assumed, how we know it works, and what it does not do.
- **Rules:** none, but it explains D1 to D3 and the known risks
- **Files:** `README.md`
- **Done when:** every command in it was run as written, it covers memory, a server and the use of AI, and it does not name the company.

## [ ] 11. A server (bonus)

The file command must give exactly the same output after every part. A new rule gets its ID in `design.md` in the part that adds its tests, because the rules test fails for an ID without a test.

### [x] 11.1 Decisions and tasks
- **Goal:** write down what we decided for the server, before any code.
- **Rules:** none yet
- **Files:** `docs/design.md`, `docs/decisions.md`, `docs/tasks.md`, `CLAUDE.md`
- **Done when:** the design has a "Server" section, and D25 to D30 give the reasons.

### [x] 11.2 CI for the branch
- **Goal:** every push to `server` runs the checks.
- **Rules:** none
- **Files:** `.github/workflows/ci.yml`
- **Done when:** a push to `server` starts the jobs.

### [x] 11.3 A model of the locks
- **Goal:** a TLA+ model of the shared ledger, with a script that checks it.
- **Rules:** none in code. The model states what the L rules will say.
- **Sizes:** 2 clients, 3 IDs in 2 parts, 3 rows at a time and a balances report.
- **Files:** `docs/tla/SharedLedger.tla`, `SharedLedger.cfg`, `check.sh`, `docs/design.md`
- **Done when:** the model passes, also the check that a waiting row holds no ID part. Each broken variant fails when we switch it on: the ID part before the account, the ID released before the deposit is stored, the state read and stored in two lock periods, check and insert of the ID apart, balances with one account after the other, and two rows with opposite lock order.

### [x] 11.4 Checks as functions
- **Goal:** move the checks of `Engine` into functions on one ID map and one account, so that a second ledger can call them.
- **Rules:** R6 to R12, unchanged
- **Files:** `src/engine/ledger.rs`
- **Done when:** no test changed, and the sample files give the same output.

### [x] 11.5 The shared ledger
- **Goal:** `SharedEngine` with a lock for each client and the used IDs in 64 parts.
- **Rules:** all R rules, through the same functions
- **Files:** `src/engine/shared.rs`, `mod.rs`, `account.rs`, `tests/histories.rs`
- **Done when:** random histories give the same result for every row, and the same balances, as `Engine`. A poisoned lock is not entered again.

### [x] 11.6 loom tests
- **Goal:** try every interleaving of a few threads on the real code. Add `loom`, only for these tests.
- **Rules:** L1, L2 (new)
- **Files:** `Cargo.toml`, `Cargo.lock`, `src/engine/shared.rs`, `docs/design.md`
- **Done when:** the tests pass, and each one fails when we break the code like the model in 11.3.

### [x] 11.7 Single lines
- **Goal:** read one complete line with the rules of the file reader.
- **Rules:** the P rules, unchanged
- **Files:** `src/reader.rs`, `src/reader/lines.rs`, `tests/input.rs`
- **Done when:** the same lines give the same result through both readers, also with an open quote, `\r\n`, a byte order mark and invalid UTF-8.

### [x] 11.8 One connection
- **Goal:** lines in, answers out, over any stream. Add `tokio` behind the feature `server`. `tower` comes in 11.9, where it is first used.
- **Rules:** S1 to S9
- **Files:** `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/server.rs`, `src/batch.rs`, `docs/design.md`, `docs/decisions.md`
- **Done when:** a test sends many rows in one write and gets every answer in order. Another sends many `balances` and does not read, and the server stops reading. Without the feature, `cargo tree` shows only `csv` and `thiserror`.

### [x] 11.9 The listener and the program
- **Goal:** accept connections with a limit of 1000, and the second program.
- **Rules:** S10 to S14
- **Files:** `Cargo.toml`, `Cargo.lock`, `src/server.rs`, `src/bin/payments-server.rs`, `tests/server.rs`, `docs/design.md`, `.github/workflows/ci.yml`, `README.md`
- **Also:** `cargo kani --lib` in CI and in the README, because there are now two programs.
- **Done when:** two real connections see each other's deposits, a full server serves the next client only after one has left, a client that still sends after an error gets the error and no reset, and `tests/command.rs` passes unchanged.

### [x] 11.10 Timeout and stop
- **Goal:** close a connection that is silent or does not take its answers, and stop cleanly with Ctrl-C.
- **Rules:** S15 to S19
- **Files:** `Cargo.toml`, `Cargo.lock`, `src/server.rs`, `src/bin/payments-server.rs`, `tests/server.rs`, `docs/design.md`
- **Done when:** tests with short times show both timeouts, and a stop that sends the open answers and ends within its limit.
- **Careful:** the time for sending covers everything that is waiting to be sent, also a whole `balances` report, and not each write alone. Otherwise a client can take a few KB every 29 seconds, and keep its place and the copy of the accounts for hours. Add a test for exactly that client. The reading after an error (S10) needs a limit as well, or a client that sends forever keeps its place.

### [x] 11.11 Measure against one lock
- **Goal:** compare `SharedEngine` with one lock around `Engine`: the ledgers alone with 8 threads, and the server with 1, 8, 100 and 1000 connections.
- **Rules:** none
- **Files:** `examples/load.rs`, `Cargo.toml`, `docs/decisions.md`. No trait in the server: the server with one lock is built in a copy outside the repo.
- **Done when:** D26 has measured numbers for clients spread evenly and for one busy client, and says how we got them. Then you decide which ledger stays.

### [ ] 11.12 README
- **Goal:** how to start the server, one example, and what it does not do.
- **Rules:** none
- **Files:** `README.md`
- **Done when:** every command in it was run as written.

### [ ] 11.13 CI
- **Goal:** check the feature and run loom.
- **Rules:** none
- **Files:** `.github/workflows/ci.yml`
- **Also:** Clippy for the loom tests, in the loom job. The normal Clippy run does not see them, because they are behind `cfg(loom)`.
- **Careful:** the loom job never uses `--all-features` or the feature `server`. `--cfg loom` is set for every package, and `tokio` has its own code behind that name, which does not build this way.
- **Done when:** Clippy and the tests run with and without the feature, loom has its own job without the feature, and the oldest Rust version builds the server too.
