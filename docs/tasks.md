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
- **Files:** `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/csv_io.rs`, `src/engine/transaction.rs`
- **Done when:** the order of the faults is tested, and the bad IDs and types from the design are refused.

### [x] 5.2 Lines and hidden rows
- **Goal:** right line numbers, and stop when a field contains a line break.
- **Rules:** P4, P11, P13
- **Files:** `src/csv_io.rs`, `docs/design.md`, `docs/decisions.md`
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

## [ ] 9. Review

### [x] 9.1 Try to break it
- **Goal:** a fresh look at the whole code, with `/hostile-review`.
- **Rules:** all
- **Files:** what the findings need
- **Done when:** every real finding is fixed in its own commit with a test, or you decided to leave it. Each fix is reviewed alone.

### [ ] 9.2 A big file
- **Goal:** measure time and memory, because D21 has only an estimate.
- **Rules:** none
- **Files:** `docs/decisions.md`
- **Done when:** D21 has measured numbers, and says how we got them.

## [ ] 10. README
- **Goal:** a reader understands in a few minutes how to run it, what we assumed, how we know it works, and what it does not do.
- **Rules:** none, but it explains D1 to D3 and the known risks
- **Files:** `README.md`
- **Done when:** every command in it was run as written, it covers memory, a server and the use of AI, and it does not name the company.
