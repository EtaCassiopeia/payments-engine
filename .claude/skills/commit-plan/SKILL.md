---
description: Show which commits you would make, and wait for my ok
disable-model-invocation: true
---

Look at `git status` and at everything that isn't committed yet. If the tests don't pass, stop and tell me.

Show me a plan as a table: the order, the message, and the files of each commit.

- Each commit does one thing and includes its tests.
- Each commit builds and passes the tests alone.
- Docs that explain a change go with that change.
- The first line of the message starts with a verb and has at most about 60 characters. If the reason isn't clear from it, add the reason after an empty line. Never "fix review comments", "update files" or "WIP".

Tell me if a file has changes that belong to different commits, and how you would split it. Also tell me if something shouldn't be committed at all.

Don't commit yet. Wait for my ok or my changes. After my ok, commit exactly that plan and show me the log.
