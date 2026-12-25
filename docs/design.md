# Rules and design

What the program does, and how it is built. The reasons are in [decisions.md](decisions.md). The first part is the file command. The bonus server has its own part, [Server](#server).

Every rule has an ID, and its tests are named after it, like `r1_short_description`.
Balances are written as available / held / total.

## Words we use

A **claim** is a dispute, resolve or chargeback row.

Every row that is not blank ends in one of these ways, unless it stops the run (E3).

| Outcome | Applies to | Balances and disputes | Uses the ID | Creates the client | Reported |
|---|---|---|---|---|---|
| Accepted | any type | change as in R1 to R5 | deposit, withdrawal | deposit, withdrawal | no |
| Refused | deposit, withdrawal | unchanged | yes | yes, except for a repeated ID | yes |
| Ignored | claim | unchanged | no | no | yes |
| Bad row | a row we cannot read as a transaction | unchanged | no | no | yes |

## R: money

| ID | Rule |
|---|---|
| R1 | A deposit adds its amount to available and total. |
| R2 | A withdrawal takes its amount from available and total. It is refused if the amount is more than available. |
| R3 | A dispute moves the amount of the deposit from available to held. Available may go below zero. |
| R4 | A resolve moves the amount back from held to available. The deposit can be disputed again. |
| R5 | A chargeback takes the amount out of held and total, and locks the account. It is final for that deposit. |
| R6 | Only an accepted deposit can be disputed. A claim for any other ID is ignored. |
| R7 | A claim must name the client of the deposit. Otherwise it is ignored. |
| R8 | A claim that does not fit the state of the deposit is ignored (see the table below). |
| R9 | A locked account refuses deposits and withdrawals. It still accepts claims. It is never unlocked. |
| R10 | A transaction ID is used once, across all clients. A deposit or withdrawal with a used ID is refused, also if the first one was refused. |
| R11 | A deposit or withdrawal creates its client, even if it is refused. A repeated ID does not. |
| R12 | Available and total must fit a Balance, and held must fit an Amount. The account works out all new values first, checks them, and only then changes anything. If one does not fit, a deposit is refused and a dispute is ignored. |
| R13 | An amount of zero is valid. A deposit of zero can be disputed and charged back like any other. |

### States of a deposit (R8)

```mermaid
stateDiagram-v2
    [*] --> Normal: deposit accepted
    Normal --> Disputed: dispute (R3)
    Disputed --> Normal: resolve (R4)
    Disputed --> ChargedBack: chargeback (R5)
```

Every other pair is ignored:

| State | dispute | resolve | chargeback |
|---|---|---|---|
| Normal | becomes Disputed | ignored | ignored |
| Disputed | ignored | becomes Normal | becomes Charged back |
| Charged back | ignored | ignored | ignored |

### Order of the checks

The first check that fails decides the outcome.

| Step | Deposit or withdrawal | Claim |
|---|---|---|
| 1 | Is the ID used? Refuse (R10). | Is the ID an accepted deposit? If not, ignore (R6). |
| 2 | Mark the ID as used, and create the client if it is new (R11). | Is it the same client? If not, ignore (R7). |
| 3 | Is the account locked? Refuse (R9). | Does the state allow it? If not, ignore (R8). |
| 4 | Withdrawal: is available too low? Refuse (R2). Deposit: would a balance overflow? Refuse (R12). | Dispute: would a balance overflow? Ignore (R12). |
| 5 | Change the balances. | Change the balances and the state. |

One result of R2: a withdrawal of zero is refused while available is below zero.

### Limits (P9, R12)

Money is a whole number of ten-thousandths.

| Type | Stored as | Smallest | Largest |
|---|---|---|---|
| Amount | `u64` | 0 | 1844674407370955.1615 |
| Balance | `i64` | -922337203685477.5808 | 922337203685477.5807 |

So there are two limits for the amount of a deposit:

| Amount | Result |
|---|---|
| above the largest Balance, but it fits an Amount | a valid row that is always refused (R12) |
| above the largest Amount | a bad row (P9) |

A withdrawal above the largest Balance is refused because the funds are too low (R2), not because of an overflow.

Held can be larger than the largest Balance while everything is still valid. It never overflows alone: if available and total fit a Balance, held fits an Amount.

## P: reading the input

| ID | Rule |
|---|---|
| P1 | The first row that is not blank is the header. We need `type`, `client`, `tx` and `amount`, in any order. Other columns are ignored. Blank names at the end of the header are not columns. |
| P2 | Names and types are lowercase and must match exactly. The types are `deposit`, `withdrawal`, `dispute`, `resolve` and `chargeback`. |
| P3 | Whitespace around names and values is removed. Whitespace means space, tab and form feed. Everything else is part of the value, also a vertical tab or a Unicode space. |
| P4 | A blank line is skipped without a report. A line with only whitespace is blank, and so is a row with only one field if that field is blank, such as `" "`. P11 is checked first. |
| P5 | A row with fewer fields than the header is a bad row. One exception: a claim may leave out the amount if that is the last column. |
| P6 | Fields after the last header column must be blank. Otherwise it is a bad row. |
| P7 | The amount of a claim is ignored, whatever it says. |
| P8 | An ID has only the digits 0 to 9, and must fit: `client` in a `u16`, `tx` in a `u32`. Leading zeros are fine: `007` is 7. |
| P9 | An amount is digits with at most one dot, and at least one digit. After the fourth decimal place only zeros are allowed. It must fit an Amount. |
| P10 | A row with text that is not valid UTF-8 is a bad row, whatever column the text is in. |
| P11 | A line break inside a field stops the run (E3). A line break is `\n` or `\r`, also alone. One `\r` at the very end of the last field belongs to the line end and is removed first. So a file that uses only `\r` is refused, and so is an open quote in the last row. This is checked before P3 and before every other check on the row. |
| P12 | Everything else about quotes is left to the CSV library. A quote opens a quoted value only as the very first character of a field, so `"5"` is 5, but in `deposit, "5"` the quotes are part of the value. |
| P13 | A row is one line, and its line number is the number of that line. The header and blank lines count. Only `\n` ends a line, so `\r\n` counts once. The last line does not need a line end. |
| P14 | A UTF-8 byte order mark at the start of the file is ignored. |

A row is a bad row if it breaks any of P2, P5, P6, P8, P9 or P10. If it has several faults, we report only the first one, in this order:

1. encoding (P10)
2. number of fields (P5, P6)
3. type (P2)
4. client (P8)
5. tx (P8)
6. amount (P9)

The exception in P5 is only for the three exact types. So `Deposit,1,1` is reported for its number of fields, not for its type.

### Types and IDs (P2, P8)

| Column | Valid | Bad |
|---|---|---|
| type | `deposit` | `Deposit`, `DEPOSIT`, empty |
| client | `1`, `007`, `65535` | `+1`, `-1`, `0x10`, `1.0`, `70000`, empty |
| tx | `1`, `007`, `70000`, `4294967295` | `+1`, `-1`, `0x10`, `1.0`, `4294967296`, empty |

### Amounts (P9)

| Valid | Read as |
|---|---|
| `5`, `5.` | 5.0000 |
| `.5` | 0.5000 |
| `007.10`, also with many more zeros in front | 7.1000 |
| `1.50000` | 1.5000 |
| `0` | 0.0000 |

The report says what is wrong. If there are several faults, it is the first one in this order:

| Reason | Bad |
|---|---|
| an unexpected character, which is named in the report | `-1`, `-0`, `+5`, `1e2`, `1_000`, `1 000`, `1.2.3` (the second dot), `٣` (a digit, but not 0 to 9) |
| no digit | empty, `.` |
| a real fifth decimal | `1.00005` |
| too large | `1844674407370955.1616` |

## E: errors

| ID | Rule |
|---|---|
| E1 | Refused, ignored and bad rows are reported on stderr with the line number and the reason, such as `line 7: refused: account is locked`. The run goes on, and they do not change the exit code. The only exception is E7. |
| E2 | The balances are written to stdout only after the whole file was read. |
| E3 | These stop the run with a message on stderr, nothing on stdout, and exit code 1: the file cannot be opened or read to the end, a needed column is missing or appears twice, the header is not valid UTF-8, or a field contains a line break (P11). |
| E4 | The program takes exactly one argument. Otherwise it prints the usage on stderr, nothing on stdout, and exits with 1. |
| E5 | If stdout cannot be written, we report it on stderr and exit with 1. Part of the output may already be written. |
| E6 | An empty file, or one with only blank lines, is not an error. The output is only the header, and the exit code is 0. |
| E7 | If a report about a row cannot be written to stderr, the run goes on and the balances are printed, but the exit code is 1. If the input or the output fails too, only that error is reported. |

## I: always true

| ID | After every row |
|---|---|
| I1 | total = available + held. |
| I2 | held is the sum of the client's deposits in the state Disputed, so it is never below zero. |
| I3 | total = accepted deposits - accepted withdrawals - charged back deposits. |
| I4 | An account is locked exactly when it has at least one charged back deposit. |
| I5 | The total of an account that is not locked is never below zero. |
| I6 | A resolve or chargeback of a disputed deposit never overflows, because R12 checks all three balances earlier. |
| I10 | A row changes only the account of the client it names. |

| ID | In every output |
|---|---|
| I7 | The header is `client,available,held,total,locked`. Then there is one row per client, sorted by client ID. |
| I8 | Money has exactly four decimals, with `-` in front if it is below zero: `1.5000`, `-80.0000`. `locked` is `true` or `false`. There are no spaces. |
| I9 | The same input gives the same output. |

## Design

One crate: a library with everything, and a small `main`. Rows go through one at a time:

```mermaid
flowchart LR
    file[CSV file] --> reader -->|Transaction| engine
    engine -->|Result with the reason| batch
    reader -->|bad row| batch
    batch --> out[balances on stdout]
    batch --> err[reports on stderr]
```

| Module | Main types | Job |
|---|---|---|
| `engine/amount.rs` | `Amount`, `Balance`, `ParseAmountError` | Read, print and calculate money. The only place with money arithmetic. |
| `engine/transaction.rs` | `Transaction`, `ClaimStep`, `ClientId`, `TxId` | A valid transaction. A deposit and a withdrawal have an amount, a claim has none. |
| `engine/rejection.rs` | `Rejection` | Why a transaction was refused or ignored. |
| `engine/account.rs` | `Account` | Available, held and the lock. Total is computed. Checks R2, R9 and R12. |
| `engine/deposit.rs` | `Deposit`, `DepositState` | The claim steps: one function with one match on state and step. It moves the money and returns the next state, or the reason. |
| `engine/ledger.rs` | `Engine` | Accounts and used IDs. Runs the checks in the right order. |
| `reader.rs` | `TransactionReader`, `Row`, `BadRow`, `ReadError` | From CSV to transactions. |
| `reader/lines.rs` | `LineReader`, `Line` | The same for a stream, one line at a time, with the code of `reader.rs`. |
| `batch.rs` | `BatchError` | One run: read, apply, report, and print the balances at the end. |
| `main.rs` | | The argument, the file and the exit code. |

- The engine has no I/O, no async, no clock and no logging. The caller adds the line number and writes the message.
- The engine keeps one record for each used ID: an accepted deposit with its client, amount and state, or only "used".
- An error from the engine means that no balance and no claim state changed. The ID may still be used, and the client created (R10, R11).

## Server

A bonus, built in task 11. The file command above does not change. The rules of this section have the IDs S1 to S19 for the server, and L1 and L2 for the locks. The reasons are in D25 to D30.

A second program, `payments-server <address>`, listens on TCP. All connections share one ledger in memory. A connection is a stream of lines like a file, and the P rules hold for it, with the exceptions below.

```mermaid
flowchart LR
    c1[client] <-->|lines and answers| t1
    c2[client] <-->|lines and answers| t2
    subgraph server [payments-server]
        listener[listener, at most 1000 connections] -->|starts one task for each client| t1[connection 1]
        listener --> t2[connection 2]
        t1 -->|Transaction| ledger
        t2 -->|Transaction| ledger
        subgraph ledger [SharedEngine]
            accounts[65,536 accounts, one lock each]
            ids[used IDs in 64 parts, one lock each]
        end
    end
```

Each connection has its own `LineReader`, which turns a line into a `Transaction` with the code of the file reader. Only the ledger is shared.

### Lines and answers

| The client sends | The server answers |
|---|---|
| its header: the first line that is not blank and not `balances` (P1) | nothing |
| a blank line (P4) | nothing |
| a row that is accepted | `ok` |
| a row that is refused, ignored or bad | the text of E1, with the line number of this connection: `line 7: refused: account is locked` |
| `balances`, at any time, also before the header | the output as in I7 and I8, then one empty line |

- Answers come in the order of the rows.
- The server collects answers. It sends them when no other complete line is waiting in what it has already read, when 8 KiB of them are collected, and before it closes. Half a line does not count.
- While a client does not take its answers, the server reads no more of its lines. So the answers of one connection never need more than those 8 KiB, also for many `balances` at once, and a client that sends many rows at once must read while it sends.
- `balances` shows every account as it was at one single moment.
- Line numbers count every line of the connection, also the header, blank lines and `balances` (P13).

### What closes a connection

The server sends `error:` with the reason, and closes this connection only. Rows that were applied before stay applied.

| Cause | Message |
|---|---|
| a fault in the header, or a line break inside a field (E3, P11) | `error:` and the text of E3 |
| a line of more than 1024 bytes, not counting its `\n` | `error: line 9 is longer than 1024 bytes` |
| the input ends in a line without a line end | `error: line 9 has no line end` |
| no complete line for 30 seconds, also if single bytes arrive | `error: no complete line for 30 seconds` |
| the client does not take its answers for 30 seconds | none, because it could not be sent |

The line without a line end is not applied. This is stricter than P13: a connection that breaks can cut an amount short, and then `5` looks like a whole amount although `50` was sent.

If the client is gone, so that reading or sending fails, the connection just ends. That is no error of the server, and nothing is reported.

### S: one connection

| ID | Rule |
|---|---|
| S1 | Each connection has its own header and its own line numbers. The header is the first line that is not blank and not `balances`. |
| S2 | Every row gets exactly one answer, in the order of the rows: `ok`, or the text of E1. The header and blank lines get none. |
| S3 | Answers are sent when no other complete line is waiting, when 8 KiB are collected, and before the connection closes. |
| S4 | While the client does not take its answers, the server reads no more of its lines. |
| S5 | `balances` is answered at any time, with the output of I7 and I8 from one moment, then one empty line. On the first line of a connection, a byte order mark before it is ignored, as before a header (P14). |
| S6 | A fault in the header or a line break inside a field is sent as `error:` with the text of E3. Then this connection closes, and no other. The rows before it stay applied. |
| S7 | A line of more than 1024 bytes, not counting its `\n`, is answered with an error and closes the connection. |
| S8 | A last line without a line end is answered with an error and is not applied. |
| S9 | If reading or sending fails, the connection ends without a report. The rows before it stay applied. |
| S10 | After an `error:` line the server sends nothing more. It reads what the client still sends, throws it away, and closes when the client closes. |
| S15 | A connection that sends no complete line for 30 seconds gets `error: no complete line for 30 seconds` and closes. Single bytes do not count. |
| S16 | Everything that waits for the client must be taken within 30 seconds, or the connection closes without a message. A `balances` report counts as one piece, however many writes it needs. |
| S17 | All the reading after an error (S10) together takes at most 30 seconds. |

The 30 seconds of S16 are for the whole piece and not for each write. Otherwise a client could take a few KB every 29 seconds, and keep its place and the copy of the accounts for hours. So a client must take a full report of about 2 MB in 30 seconds.

A silent client can keep its place for up to 60 seconds: 30 until the error of S15, and 30 more for the reading after it (S17), if it does not close.

S10 is there because a client may still be sending when the error comes. If the server closed at once with unread input, the system would reset the connection, and the client could lose the answers that were already on the way.

### S: the server as a whole

| ID | Rule |
|---|---|
| S11 | At most 1000 connections are served at a time. While the server is full, it accepts no new one. |
| S12 | If accepting fails, for example with too many open files, the server waits 100 ms and tries again. It does not stop. Only the first failure in a row gets a line on stderr. |
| S13 | If a connection panics, the server stops, also while it waits for a free place or for a new client. The exit code is 1. |
| S14 | The program takes exactly one argument, the address to listen on: `payments-server 127.0.0.1:7878`. With anything else it prints the usage, and the exit code is 1. When it listens, it prints `listening on` and the real address to stdout, so port 0 can be used. |
| S18 | On Ctrl-C the server accepts nobody new. Every connection applies the complete lines that it already has, sends the answers and closes its side, as if its input had ended. Then it waits until the client closes too, for the reason of S10. When all are closed, the exit code is 0. |
| S19 | Connections that are still open 5 seconds after Ctrl-C are cut. So the stop takes 5 seconds if any client keeps its connection open. If a connection panics in that time, the exit code is still 1. |

The times are in one small struct, `Times`, so that the tests can use short ones.

### The server as a whole

- At most 1000 connections at a time. While it is full, the server does not accept. New connections wait in the queue of the system.
- Ctrl-C stops it. It accepts no more, and every connection applies the complete lines it has already read, sends the answers and closes. Connections that are still open after 5 seconds are cut. The exit code is 0.
- If any connection panics, the server stops with exit code 1. A panic under a lock can leave a balance half changed, so such a lock is never entered again.
- Nothing is stored. A restart starts from zero.
- Rows of different connections are applied in the order in which they arrive. So I9 holds for one connection, but not for several at once.

### The shared ledger

`SharedEngine` gives the same results as `Engine`, but through `&self`, for many threads. The checks are functions in `ledger.rs` that both call, so no rule is written twice.

| Part | Stored as | Lock |
|---|---|---|
| accounts | 65,536 slots, one for each possible client ID, empty until R11 creates the client | one for each slot |
| used IDs | 64 maps, chosen by the ID modulo 64 | one for each map |

| Row | Locks, in this order |
|---|---|
| deposit, withdrawal | the account of its client, then the map of its ID |
| claim | the account of the client it names, then the map of the ID |
| `balances` | every account, by rising client ID, and no map |

Here client 1 is busy. The second row for it waits, but it holds no ID part. So the row for client 2 goes on, although its ID is in the same part:

```mermaid
sequenceDiagram
    participant A as Row 1, client 1
    participant B as Row 2, client 1
    participant C as Row 3, client 2
    participant L as Accounts
    participant I as ID part 5
    A->>L: lock account 1
    B->>L: lock account 1
    Note over B: waits
    C->>L: lock account 2
    C->>I: lock
    Note over C: applies the row
    C->>I: unlock
    C->>L: unlock account 2
    A->>I: lock
    Note over A: applies the row
    A->>I: unlock
    A->>L: unlock account 1
    L-->>B: has account 1 now
```

- A row holds both locks until it is done. So no other row can see a used ID without its deposit, or a state without its money.
- A row that waits for an account holds nothing. So a busy client makes only its own rows wait.
- A claim with the wrong client is ignored under the account that it names. It never touches the account of the deposit (R7).
- `balances` holds all accounts together, copies them and lets go. The text is made afterwards.
- A limit: the copy lives until its report is sent, and with all 65,536 clients it is about 2 MB. So 1000 connections that ask at once and read slowly need about 2 GB. The time limit for sending ends this, because it covers the whole report (S16).

### L: rows at the same time

| ID | Rule |
|---|---|
| L1 | Rows that run at the same time get the answers, and leave the balances, of some order of the same rows one at a time. In that order, the rows of one connection keep their order. |
| L2 | A balances report shows all accounts as they were at one moment of that order. |

The loom tests are named after these rules. They are not part of `cargo test`:

```sh
RUSTFLAGS="--cfg loom" cargo test --release --lib loom
```

We broke the code in the six ways of the model, one at a time. This is the test that failed each time:

| Break | Caught by |
|---|---|
| The ID part before the account | `waiting_deposit_holds_no_part`, `waiting_claim_holds_no_part` |
| Claims take the ID part first | `l1_withdrawal_and_dispute_of_one_client`, as a deadlock |
| The ID part is free before the deposit is stored | `l1_dispute_behind_a_repeated_id` |
| The state is read and stored in two lock periods | `l1_two_disputes_of_one_deposit` |
| The ID is checked and marked in two lock periods | `l1_same_id_on_two_connections` |
| Balances lock one account after the other | `l2_report_is_from_one_moment` |

loom cannot see the first one. With the ID part first, every answer is still right, and only the waiting is wrong. The two tests for it use real threads and are part of `cargo test`.

### New modules

| Module | Main types | Job |
|---|---|---|
| `engine/shared.rs` | `SharedEngine` | The ledger behind locks. Only the standard library. |
| `server.rs` | `listen`, `Times`, `ConnectionPanicked` | Accepts the clients, with the limit and the stop. Only with the feature `server`. Its tests cover the connection too. |
| `server/connection.rs` | | One connection: lines in, answers out, and its times. |
| `bin/payments-server.rs` | | The address and the exit code. Only with the feature `server`. |

### How we know the locks are right

| What can go wrong | Tool | What this tool cannot do |
|---|---|---|
| The lock design allows a deadlock, or a result that no order of single rows gives | A TLA+ model, run by hand with `docs/tla/check.sh` | Check the Rust code. It also has no time and no fairness |
| The code does not follow the design | loom tests: every interleaving of two threads, compared with `Engine` | Go beyond a few rows and a ledger with two slots |
| The shared ledger reads a rule differently from `Engine` | Random histories through both | Find what the histories do not reach |

### The model of the locks

The model is `docs/tla/SharedLedger.tla`. This command checks it, and needs the TLA+ tools (`tlc`) with Java. It takes about 8 minutes.

```sh
docs/tla/check.sh
```

- **Sizes:** 2 clients, 3 IDs in 2 parts (IDs 1 and 3 share a part), 3 rows at the same time, and one balances report. Each row can have any of the five types, any client and any ID. A run starts from an empty ledger, or from one where client 1 has a disputed deposit.
- **Steps:** a row is modelled as its single steps: take a lock, check the ID, mark it, change the account, store the record, let go. So only the locks make a row whole.

TLC tries every interleaving of these steps, and checks:

| Check | When |
|---|---|
| No deadlock | in every state |
| Held is the sum of the disputed deposits (I2) | whenever nobody holds the account |
| The total is the stored deposits minus the withdrawals (I3) | whenever nobody holds the account |
| A row that waits for a busy account holds no ID part | in every state |
| All answers, the report and the final ledger are those of some order of the same operations one at a time. An operation that was done before another started comes first in that order | at the end |

Each broken variant of the design must fail. The script runs them too:

| Variant | What it breaks | Caught by |
|---|---|---|
| `id_first` | A row takes the ID part before the account | the check for a waiting row |
| `opposite_order` | Claims take the ID part first, the other rows the account | a deadlock |
| `id_released_early` | The ID part is free between marking the ID and storing the deposit | the order one at a time |
| `state_in_two_periods` | A claim reads the state, lets go, and locks again to move the money | held and the disputed deposits |
| `check_then_insert` | The ID is checked and marked in two lock periods | the total and the stored deposits |
| `balances_one_by_one` | The report locks and copies one account after the other | the order one at a time |

What the model does not show:

- It has no time and no fairness. So it does not show that a balances report gets its turn at a busy account.
- Its rows and its one-at-a-time order use the same money rules. A wrong money rule would pass.
- Three rows and one report. A fault that needs four rows at the same time would pass.

## How we know it works

| What can go wrong | Cheapest tool that catches it | What this tool cannot do |
|---|---|---|
| Mixed up kinds of money, a claim with an amount, a forgotten pair of state and step | Types | Check that a value or a result is right |
| Unchecked arithmetic or an `as` cast in the engine | Two Clippy lints, as errors | See that a check is missing, such as the one for total |
| A rule is built wrong, or the checks run in the wrong order | Unit tests, named after the rule | Find cases we did not think of |
| A rule has no test | A test that compares the IDs in this file with the test names | See if the test really checks the rule |
| Balances go wrong after a long history (I rules) | Property tests with random transactions | Try everything. They only take samples |
| Odd input makes the program panic, or changes an amount | Property tests with random bytes and amounts | The same |
| An overflow or a wrong claim step at a rare value | Kani, for the money arithmetic and the claim steps: it checks all values | Check what we did not state. We do not use it for text, maps or long histories, because it does not scale well there |
| Our tests pass although the code has a bug | Mutation tests with `cargo-mutants` | Try more than small changes. Some reported changes make no real difference, so a person must look |
| A catch-all arm hides a new state or step | Review. The Clippy lint for this does not look inside pairs | |
| We read the task wrong | No tool. See D1 to D3 | |
