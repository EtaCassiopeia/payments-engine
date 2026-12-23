# Rules

What the program does. The reasons are in [decisions.md](decisions.md).

Every rule has an ID, and its tests are named after it, like `r1_short_description`.
Balances are written as available / held / total.

## Words we use

Every row that is not blank ends in one of these ways, unless it stops the run (E3).

| Outcome | Applies to | Balances and disputes | Uses the ID | Creates the client | Reported |
|---|---|---|---|---|---|
| Accepted | any type | change as in R1 to R5 | deposit, withdrawal | deposit, withdrawal | no |
| Refused | deposit, withdrawal | unchanged | yes | yes, except for a repeated ID | yes |
| Ignored | dispute, resolve, chargeback | unchanged | no | no | yes |
| Bad row | a row we cannot read as a transaction | unchanged | no | no | yes |

## R: money

| ID | Rule |
|---|---|
| R1 | A deposit adds its amount to available and total. |
| R2 | A withdrawal takes its amount from available and total. It is refused if the amount is more than available. |
| R3 | A dispute moves the amount of the deposit from available to held. Available may go below zero. |
| R4 | A resolve moves the amount back from held to available. The deposit can be disputed again. |
| R5 | A chargeback takes the amount out of held and total, and locks the account. It is final for that deposit. |
| R6 | Only an accepted deposit can be disputed. A dispute row for any other ID is ignored. |
| R7 | A dispute, resolve or chargeback must name the client of the deposit. Otherwise it is ignored. |
| R8 | A dispute row that does not fit the state of the deposit is ignored (see the table below). |
| R9 | A locked account refuses deposits and withdrawals. It still accepts disputes, resolves and chargebacks. It is never unlocked. |
| R10 | A transaction ID is used once, across all clients. A deposit or withdrawal with a used ID is refused, also if the first one was refused. |
| R11 | A deposit or withdrawal creates its client, even if it is refused. A repeated ID does not. |
| R12 | If available, held or total would not fit its type, a deposit is refused and a dispute is ignored. |
| R13 | An amount of zero is valid. A deposit of zero can be disputed and charged back like any other. |

### States of a deposit (R8)

| State | dispute | resolve | chargeback |
|---|---|---|---|
| Normal | becomes Disputed | ignored | ignored |
| Disputed | ignored | becomes Normal | becomes Charged back |
| Charged back | ignored | ignored | ignored |

### Order of the checks

The first check that fails decides the outcome.

| Step | Deposit or withdrawal | Dispute, resolve or chargeback |
|---|---|---|
| 1 | Is the ID used? Refuse (R10). | Is the ID an accepted deposit? If not, ignore (R6). |
| 2 | Mark the ID as used, and create the client if it is new (R11). | Is it the same client? If not, ignore (R7). |
| 3 | Is the account locked? Refuse (R9). | Does the state allow it? If not, ignore (R8). |
| 4 | Withdrawal: is available too low? Refuse (R2). Deposit: would a balance overflow? Refuse (R12). | Dispute: would a balance overflow? Ignore (R12). |
| 5 | Change the balances. | Change the balances and the state. |

One result of R2: a withdrawal of zero is refused while available is below zero.

## P: reading the input

| ID | Rule |
|---|---|
| P1 | The first row that is not blank is the header. We need `type`, `client`, `tx` and `amount`, in any order. Other columns are ignored. Blank names at the end of the header are not columns. |
| P2 | Names and types are lowercase and must match exactly. The types are `deposit`, `withdrawal`, `dispute`, `resolve` and `chargeback`. |
| P3 | ASCII whitespace (such as spaces and tabs) around names and values is removed. Other Unicode spaces are part of the value. |
| P4 | A blank line is skipped without a report. A line with only whitespace is blank, and so is a row with only one field if that field is blank, such as `" "`. |
| P5 | A row with fewer fields than the header is a bad row. One exception: a dispute, resolve or chargeback may leave out the amount if that is the last column. |
| P6 | Fields after the last header column must be blank. Otherwise it is a bad row. |
| P7 | The amount of a dispute, resolve or chargeback is ignored, whatever it says. |
| P8 | An ID has only the digits 0 to 9, and must fit: `client` in a `u16`, `tx` in a `u32`. Leading zeros are fine: `007` is 7. |
| P9 | An amount is digits with at most one dot, and at least one digit. After the fourth decimal place only zeros are allowed. It must fit the type we store it in. |
| P10 | A row with text that is not valid UTF-8 is a bad row, whatever column the text is in. |
| P11 | A line break inside a field stops the run (E3). A line break is `\n` or `\r`, also alone. This is checked before P3 and before every other check on the row. |
| P12 | Everything else about quotes is left to the CSV library. A quote opens a quoted value only as the very first character of a field, so `"5"` is 5, but in `deposit, "5"` the quotes are part of the value. |
| P13 | The line number of a row is the line where it starts. The header and blank lines count. A line ends with `\n`, and only `\n` is counted, so `\r\n` counts once. The CSV library also ends a row at a `\r` alone, so two rows can have the same line number. |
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

| Valid | Read as | | Bad | Why |
|---|---|---|---|---|
| `5` | 5.0000 | | empty | no digit |
| `5.` | 5.0000 | | `.` | no digit |
| `.5` | 0.5000 | | `-1`, `-0`, `+5` | sign |
| `007.10` | 7.1000 | | `1e2` | exponent |
| `1.50000` | 1.5000 | | `1_000`, `1 000` | separator |
| `0` | 0.0000 | | `1.00005` | a real fifth decimal |

## E: errors

| ID | Rule |
|---|---|
| E1 | Refused, ignored and bad rows are reported on stderr with the line number and the reason. The run goes on, and they do not change the exit code. The only exception is E7. |
| E2 | The balances are written to stdout only after the whole file was read. |
| E3 | These stop the run with a message on stderr, nothing on stdout, and exit code 1: the file cannot be opened or read to the end, a needed column is missing or appears twice, the header is not valid UTF-8, or a field contains a line break (P11). |
| E4 | The program takes exactly one argument. Otherwise it prints the usage on stderr, nothing on stdout, and exits with 1. |
| E5 | If stdout cannot be written, we report it on stderr and exit with 1. Part of the output may already be written. |
| E6 | An empty file, or one with only blank lines, is not an error. The output is only the header, and the exit code is 0. |
| E7 | If a report about a row cannot be written to stderr, the run goes on and the balances are printed, but the exit code is 1. |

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

## Not decided yet

The type we store money in, and so the largest amount in P9 and R12. That belongs to the design step.
