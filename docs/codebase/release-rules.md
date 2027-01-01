# rules of releases

release notes are the github release body for the tag, not a file in the repo. people skim them to see what changed since their version, so keep them to one screen.

## what to do

- bump the version in `Cargo.toml`, commit it, then tag `vX.Y.Z`. the tag runs the release workflow and publishes the image.
- get the range with `git log --oneline vPREV..vNEXT`. read the diff of any commit whose subject does not say what a user sees.
- read the `README.md` and `SECURITY.md` diffs in the range; they name the user-facing effects.
- leave out internal work: refactors, tests, ci, docs, formatting and dependency bumps.
- name what the user sees (tools, env vars, ui labels). leave out file paths, types, migrations and commit subjects.
- check every number, default and name against the diff.
- add an upgrade note only when the user must act, one line per item.
- end with the compare link: `**Full Changelog**: https://github.com/mvdschee/frammy/compare/vPREV...vNEXT`.

## format

`**Highlights**`: three to five bullets, one sentence each. say what is different after upgrading; keep implementation detail out.

`**Features**`: one line per change, tagged:

- `new:` a feature
- `changed:` different behavior
- `fixed:` a bug fix
- `security:` a broken boundary now closed
- `note:` an upgrade step

eight to twelve bullets is enough. no nested bullets. add `Improvements` or `Contributions` only when the notes need them.

```markdown
**Highlights**
- one sentence per major change.

**Features**
- new: what it does.
- changed: what behaves differently.

**Full Changelog**: https://github.com/mvdschee/frammy/compare/vPREV...vNEXT
```
