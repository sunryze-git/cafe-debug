# Agent instructions

Follow the "Branches and pull requests", "Releases" and "Commits" sections of
[CONTRIBUTING.md](CONTRIBUTING.md) exactly. In particular:

- Never commit or push to `main`. Work on a `<type>/<topic>` branch and open a pull request.
- Update a branch with `git rebase origin/main`, never by merging `main` into it.
- Set every pull request's milestone to the release it ships in.
- Keep changelog entries in the commit of the change they describe.
- Do not delete branches, worktrees or tags, force-push, or change repository settings unless the
  user asks.
- Do not create a branch or pull request for something that belongs in the current one.
- Before finishing a change to the desktop app, go through the
  [UI self-review checklist](docs/design.md#self-review-checklist) and fix what fails.
