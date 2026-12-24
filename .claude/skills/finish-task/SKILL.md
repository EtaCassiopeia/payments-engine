---
description: Update the docs, commit the rest and show the state
disable-model-invocation: true
argument-hint: [task from docs/tasks.md]
---

We are done with this task: $ARGUMENTS

1. Mark it as done in `docs/tasks.md`, if that file has it.
2. If we decided something in this task that isn't in the docs, add it now. Rules go to `docs/design.md`, reasons to `docs/decisions.md`.
3. Run the checks from `CLAUDE.md`. If one fails, stop and tell me.
4. Commit what isn't committed yet. You don't need to show me a plan for the docs. If there is code left, show me first.
5. Show me `git status` and the commits on `main` that aren't pushed yet.

Then stop. I push.
