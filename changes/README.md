# Release notes

Every change a user can notice (new feature, improvement, bug fix) gets its own
file here. The app shows them under "What's new" when an update is ready, and
once more after the restart.

```md
---
type: fixed
---
The scan no longer stops when a driver answer is missing.
```

- File name: short and descriptive, e.g. `scan-driver-missing.md`. One change per file.
- `type`: `new`, `improved` or `fixed`.
- Write the text in English, for the user, in one or two sentences (400
  characters at most). No file names, function names or internal details.
- Internal changes (refactors, tests, docs, the plan) need no file.

`npm run build:tauri` collects the files into `latest.json`. `npm run publish`
moves them to `released.json` and `CHANGELOG.md` and deletes them once the
release is published. A failed or local build clears nothing. Never edit
`released.json` or `CHANGELOG.md` by hand.

## Commit message

With the hook installed (`npm run hooks:install`, once per clone) the commit
message becomes the release notes staged in that commit when the message is
empty. A message you write yourself is always kept. Without staged notes the
message is unchanged.
