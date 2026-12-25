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

Many streams at the same time are the bonus at the end of this page.

## Known risks

- After a skipped row, later rows of that client may be decided on a wrong balance. So read the reports, correct the file and run it again.
- A file that was cut short can look complete.

Two rare ones are in [docs/decisions.md](docs/decisions.md#known-risks).

## Bonus: a small server

This part is extra. The file command above does not change: it is still what a plain `cargo run` starts, and without the feature `server` the build has the same two libraries as before.

```sh
cargo run --release --features server --bin payments-server -- 127.0.0.1:7878
```

It prints `listening on 127.0.0.1:7878` and takes up to 1000 connections. All of them share one ledger in memory. A connection is a CSV stream like a file, with its own header and its own line numbers. Every row gets an answer: `ok`, or the text that the file command writes to stderr. The line `balances` gives all balances as they were at one moment, and then an empty line.

```sh
printf 'type,client,tx,amount\ndeposit,1,1,100\nwithdrawal,1,2,250\ndispute,1,1\nbalances\n' | nc 127.0.0.1 7878
```

```
ok
line 3: refused: not enough available funds
ok
client,available,held,total,locked
1,0.0000,100.0000,100.0000,false

```

A second connection sees what the first one did. Here its first deposit uses an ID that is already taken:

```sh
printf 'type,client,tx,amount\ndeposit,2,1,5\ndeposit,2,3,5\nbalances\n' | nc 127.0.0.1 7878
```

```
line 2: refused: transaction ID was already used
ok
client,available,held,total,locked
1,0.0000,100.0000,100.0000,false
2,5.0000,0.0000,5.0000,false

```

A wrong header, a line break inside a field, a line of more than 1024 bytes or 30 seconds without a complete line close that one connection, with a line like `error: column `tx` is missing`. Ctrl-C stops the server: it accepts nobody new, answers the lines it already has, and ends with exit code 0. The rules are S1 to S19 in [docs/design.md](docs/design.md#server).

### One lock for each client

Two rows wait for each other only if they have the same client, or if their IDs are in the same one of 64 parts. We compared this with the simple way, one lock around the whole engine, and wanted to take the simple way if it was just as fast. It was not:

| Rows per second | A lock for each client | One lock |
|---|---|---|
| the ledgers alone, 8 threads, 50,000 clients | 36.5 million | 5.0 million |
| the server, 8 connections, 50,000 clients | 5.4 million | 1.6 million |
| the server, 8 connections, one busy client | 1.8 million | 1.9 million |

So it is about 3 times faster in the server when the rows are for many clients, and about 10% slower when they are all for one. [D26](docs/decisions.md) has all the numbers and says how we measured them, with `examples/load.rs`.

### How we tested it

```sh
cargo test --all-features
cargo clippy --all-targets --all-features -- -D warnings
RUSTFLAGS="--cfg loom" cargo test --release --lib loom
docs/tla/check.sh
```

- **The same checks for both ledgers.** The money rules are written once, and random histories must give the same answers and balances from the shared ledger as from the plain engine.
- **A TLA+ model of the locks.** It tries every order of three rows and a balances report, and checks that the result is one that the rows could also give one after the other. Six broken versions of the design must fail. It needs `tlc`, takes about 8 minutes, and is run by hand.
- **loom tests for the code.** They try every interleaving of two threads on the real ledger. They run in CI.
- **Tests with real sockets** for the limit of connections, the times, a client that is gone or too slow, and the stop.
- **The load program** checks every answer and all balances at the end of every run.

### Limits

- Everything is in memory. A restart starts from zero, and the used IDs grow for as long as the server runs.
- Rows of different connections are applied in the order in which they arrive. Only inside one connection is the order that of the file.
- If a connection breaks, the client cannot know whether its last rows were applied.
- Only Ctrl-C stops the server cleanly, and that takes 5 seconds if a client keeps its connection open. The signal `TERM` ends it at once, and answers that were not sent yet are lost.
- There is no login and no encryption. Whoever reaches the port can send rows and read every balance.
- A client must take a full balances report, about 2 MB with every possible client, within 30 seconds.
- The numbers 1000, 1024, 30 and 64 are fixed, and only the kind of lock was measured.

## Use of AI

I built this with Claude Code. It wrote the code, the tests and most of the text in `docs/`. I made the decisions: for each open point it gave me options with their costs, and I chose. I reviewed each step before it was committed. The rules for this work are in [CLAUDE.md](CLAUDE.md).

I did not rely on its word that the code is right. That is what the tests, the proofs and the mutation tests are for. A separate review by an AI that had not seen the work found a real bug: if a pipe sent the byte order mark alone, the whole file was read as empty, with exit code 0. It is fixed and has a test.
