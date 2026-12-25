# Payments engine

Reads deposits, withdrawals, disputes, resolves and chargebacks from a CSV file, and writes the balance of every client as CSV.

## Run it

You need Rust 1.85 or newer.

```sh
cargo run -- tests/samples/claims.csv > accounts.csv
```

`accounts.csv` then contains:

```csv
client,available,held,total,locked
1,100.0000,50.0000,150.0000,false
2,-60.0000,80.0000,20.0000,false
3,25.0000,0.0000,25.0000,true
4,-10.0000,0.0000,-10.0000,true
```

A row that we skip is reported on stderr with its line and the reason, such as `line 7: refused: account is locked`. The run goes on, and the exit code stays 0. If the file cannot be read to the end, the header is wrong, or a field contains a line break, there are no balances and the exit code is 1. If only a report cannot be written, the balances are printed, but the exit code is 1 too.

## What we assumed

Another reading of these three points gives another output:

- **Only deposits can be disputed.** The money of a withdrawal has already left, so there is nothing to hold.
- **A locked account still accepts disputes, resolves and chargebacks**, but no deposits or withdrawals. Otherwise held money would be stuck.
- **A dispute, resolve or chargeback does not create a client.** It needs a deposit that exists, so for a new client it is an error.

Available can go below zero, if a client has spent a deposit before it is disputed. All rules are in [docs/design.md](docs/design.md), and the reasons in [docs/decisions.md](docs/decisions.md).

## How it is built

- `src/engine/` has the money rules, without any input or output.
- `src/reader.rs` reads the rows, `src/batch.rs` does one run, and `src/main.rs` is the command.

Money is a whole number of ten-thousandths, never a float. Every calculation is checked for overflow, and a row that would overflow changes no balance. There is no `unsafe` code.

We don't use `serde`, because with it the CSV library accepts numbers like `0x10` and `+1`, and we have to check the header and every field ourselves anyway ([D23](docs/decisions.md#d23-two-libraries-csv-and-thiserror)).

## How we know it works

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

- **Types and lints** stop mixed up kinds of money and unchecked arithmetic in the engine.
- **Every rule has an ID and at least one test** with that ID in its name. A test checks that none is missing.
- **Sample files** in `tests/samples/` run through the real program.
- **Random tests** try long histories and odd input.

Two more tools are optional and must be installed first. Kani proves the money arithmetic and the dispute steps for all values. `cargo-mutants` changes the code and checks that a test fails.

```sh
cargo install --locked kani-verifier --version 0.69.0
cargo kani setup
cargo kani --lib

cargo install --locked cargo-mutants --version 27.1.0
cargo mutants
```

None of this can show that we understood the task correctly. That is why the assumptions come first.

## Big files

The file is read as a stream, but we remember every transaction ID, to find repeated ones and to dispute old deposits. On an Apple M4, with `--release`, 10 million rows took 2 seconds and 0.84 GB, and 100 million rows took 24 seconds and 6.7 GB. [D21](docs/decisions.md) says how we measured, and what we would change for bigger files.

This branch has no server. The engine can be used in one, because it has no input or output of its own. See the bonus below.

## Known risks

- After a skipped row, later rows of that client may be decided on a wrong balance. So read the reports, correct the file and run it again.
- A file that was cut short can look complete.

Two rare ones are in [docs/decisions.md](docs/decisions.md#known-risks).

## Bonus: a small server

The branch [`server`](https://github.com/EtaCassiopeia/payments-engine/tree/server) has a small async TCP server on the same engine. It is one node, and everything is in memory only.

- Tokio serves many connections, and tower limits how many.
- Every client has its own lock. With many clients that is about 3 times faster than one lock around everything.
- A TLA+ model checks the design of the locks, and loom tests check the code.

The details are in the README of that branch.

## Use of AI

I built this with Claude Code. It wrote the code, the tests and most of the text in `docs/`. I made the decisions: for each open point it gave me options with their costs, and I chose. I reviewed each step before it was committed. The rules for this work are in [CLAUDE.md](CLAUDE.md).

I did not rely on its word that the code is right. That is what the tests, the proofs and the mutation tests are for. A separate review by an AI that had not seen the work found a real bug: if a pipe sent the byte order mark alone, the whole file was read as empty, with exit code 0. It is fixed and has a test.
