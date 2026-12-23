---
description: Read my review comments on the pull request, and answer them here
disable-model-invocation: true
---

I reviewed the pull request of this branch. Read all my comments:

1. `gh pr view --json number,title`
2. `gh pr view --comments`
3. `gh api repos/{owner}/{repo}/pulls/NUMBER/comments`, with the number from the first command

For each comment, show me the file and the line, my comment in a few words, and your answer: do you agree, and why? If you can check it by running something, do that in a copy outside the repo. If you don't agree, say so, and give me your best reason.

Don't change anything yet. Wait for my decision. After it:

- Make each change that we agreed on, run the tests, and commit it alone. The message says what is better now, not that it was a review comment.
- If we keep something as it is, write the reason in `docs/decisions.md`.
- At the end, show me a list: each comment, and the commit that belongs to it.

Never write anything on GitHub. I do that.
