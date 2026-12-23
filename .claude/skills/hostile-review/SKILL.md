---
description: Try to break the code and report only what really breaks
disable-model-invocation: true
context: fork
background: false
model: opus
---

You have not seen how this code was written, and that is the point. Trust only the files.

Read `docs/design.md`, then the code. Assume there is a bug and look for it. $ARGUMENTS

Try to:

- create or lose money
- get a wrong balance with exit code 0
- make it panic
- make one client affect another
- find a rule the code doesn't follow, or a test that would pass on broken code
- if there are optional features: make one change what the default build does
- if there is a server: lose a row that was answered, make a slow connection hurt the others, or make it deadlock

For each problem, write a test that fails because of it. If you can't, say it is a guess. Remove those tests when you are done, and don't fix anything.

List what you found, worst first: what happens, how to make it happen, and where. If you found nothing, say what you tried.
