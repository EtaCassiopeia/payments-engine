# CLAUDE.md

How we work in this repo. The rules and the design are in `docs/design.md`, and the reasons are in `docs/decisions.md`. Read the rule before you change its code.

## How we work

1. One step at a time. When it is done, stop and tell me what changed and what I should look at.
2. When there is a choice to make, give me the options, what each one costs, and your recommendation. I decide.
3. Before a new module, show me its public types and functions.
4. Write tests first. Every rule has an ID, and its tests are named after it, like `r1_short_description`.
5. A rule changes in `docs/design.md` first, then in the tests, then in the code.
6. If something isn't covered by the rules, ask.
7. If a test, a rule and the code disagree, find out which one is wrong and tell me. Don't change one just to match the others.
8. If you think I'm wrong, say so.
9. If a check fails, find the cause first and tell me. Don't switch off a lint or change a test only to make it pass.
10. If I give you a decision that doesn't fit what you found, tell me before you change anything.
11. Before using a library in a way this repo hasn't yet, check its current documentation. Don't write it from memory.
12. Change files with the edit tool, not with a script or a shell command, so that I can see every change.

Before saying something is done, run the checks and show me the result: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`. If there are Cargo features, run clippy and the tests with `--all-features` too.

## Code

- No `unsafe`. No `unwrap`, `panic!` or unchecked indexing on anything that comes from input. `expect` only for something that can't happen, and the message says why.
- No floats for money.
- No `_ =>` when matching our own enums, also not inside a pair. Clippy does not find that one.
- No trait until there are two implementations.
- Comments say why, not what. Less code is better.
- Ask before adding a dependency.

## Design in short

- A claim is a dispute, resolve or chargeback. A deposit or withdrawal is refused, a claim is ignored, and a row we can't read is a bad row.
- The engine has no I/O, no async, no clock and no logging. It returns the reason, and the caller adds the line number and writes the message.
- Money is a whole number of ten-thousandths: `Amount` is a `u64`, `Balance` is an `i64`. Checked arithmetic only, no `as`, and never convert held to a signed number.
- An account works out all new values, checks them, total too, and only then changes.
- Only the one match in `engine/deposit.rs` decides claim steps. It moves the money and returns the next state.
- Nothing goes to stdout before the whole file is read. No `eprintln!` and no `env::args`, because both can panic.
- We trim fields and read numbers ourselves, never with the CSV library.
- `reader.rs` stays at about 200 lines without tests. Ask before a rare case makes it much longer.
- The only libraries are `csv` and `thiserror`. The server adds `tokio` and `tower`, only behind the feature `server`, and `loom` only for its tests.
- The file command gives exactly the same output with and without the server.
- The shared ledger locks the account first, then the ID part, and holds both until the row is done. Balances lock every account in rising order, and no ID part. A change to the locks goes into the TLA+ model first.

## Repo

- Never name the company, and never copy text from the brief into the repo. Write rules in our own words.
- We work on `main`, and on `server` for the bonus, without other branches or pull requests. I review here in the session, before you commit. Never create or switch a branch. If any other branch is checked out, stop and tell me.
- I push, and I write everything on GitHub. You may read there. Answer me in the session, and never post.
- Show me the plan before you commit code, like in `/commit-plan`. When I say "commit this", or ask for one commit for each fix, that is my ok.
- One change per commit, with its tests. Each commit builds and passes the tests alone. Never mix a cleanup with a change of behaviour. Say why, in the imperative. No attribution lines. The README says how AI was used.
