---
name: github-release
description: "Create a GitHub release for Vidzi (the app in this repo, successor of VLC Tracker). TRIGGER when: user asks to create a release, publish a version, cut a release, 'zrób release', 'utwórz release', 'wydaj wersję'."
---

# GitHub Release Workflow

## 0. Read build documentation

Read `.claude/docs/build.md` for: the GitHub repo, the version marker (`version` in
`src-tauri/Cargo.toml`), the build command, the artifact path and the CHANGELOG location.

**If `.claude/docs/build.md` does not exist — stop immediately and inform the user.**

Read `.claude/skills/github-release/changelog-example.md` for the CHANGELOG format.

All commands run from the repo root (`REPO_ROOT=$(git rev-parse --show-toplevel)`) unless noted.
Make sure you are on `main` with a clean working tree (apart from what this release changes); if
not, stop and ask. This holds for the first release too: it is made after `refactor/tauri` is
merged into `main`.

## 1. Determine the previous version

```bash
git tag --sort=-version:refname | head -1
```

A tag → that is `{PREV_VERSION}`, and the log in step 2 starts at it.

**No tag = the first release of Vidzi.** The previous release is the last one of the C# version
(VLC Tracker), marked only by its commit. Read its version from that commit: the `.csproj` exists
only in git history, and `src-tauri/Cargo.toml` holds a development version that was never released.

```bash
PREV_COMMIT=$(git log --grep='^build: release' -1 --format=%H)
git show "$PREV_COMMIT:VlcTracker.Service/VlcTracker.Service.csproj" | grep '<Version>'
```

## 2. Analyze changes since the previous release

```bash
git log {PREV_TAG_OR_RELEASE_COMMIT}..HEAD --oneline
```

- **Breaking changes** (settings format change without fallback, data loss, removed feature) →
  suggests **Major**
- **New features** (`feat:`) → suggests **Minor**
- **Fixes and small improvements** only → suggests **Patch**

## 3. Propose version with AskUserQuestion

Compute each bump from `{PREV_VERSION}` and ask with 3 options, recommendation first with
"(Recommended)" and a one-line reason in each description. Save the answer as `{VERSION}` in the
form `vX.Y.Z` and `{NUMERIC_VERSION}` = `X.Y.Z`.

First release of Vidzi: do not ask, the version is `v1.0.0` (decided by the user on 2026-12-19).

## 4. Ask for changelog description

Ask the user for the release description as raw Markdown. Save as `{CHANGELOG_BODY}`.

First release of Vidzi: `{CHANGELOG_BODY}` must also contain this (show it to the user):

```markdown
## Upgrading from VLC Tracker

Vidzi has its own database and settings and does not read the old ones. You can uninstall the old
version in Windows Settings → Apps → VlcTracker.
```

Later releases: remind the user that choosing "Uninstall before installing" in the installer drops
the autostart entry (build.md, "Upgrading over an older version"), and ask whether to say so in the
notes.

## 5. Bump the version

- Set `version = "{NUMERIC_VERSION}"` under `[package]` in `src-tauri/Cargo.toml` (nothing to change
  in `tauri.conf.json` or `package.json`).
- Refresh `Cargo.lock`, then check that the diff touches only the `vidzi` package:
  ```bash
  (cd src-tauri && cargo check)
  git diff src-tauri/Cargo.lock
  ```

## 6. Update CHANGELOG.md

If `CHANGELOG.md` does not exist, create it. Otherwise confirm its first `## v` heading matches
`{PREV_VERSION}`. Prepend:

```markdown
<div align="right">

## {VERSION} ({TODAY_DATE})

</div>

{CHANGELOG_BODY}

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/{PREV_VERSION}...{VERSION}

```

Omit the Full Changelog line when `{PREV_VERSION}` has no tag on GitHub (the compare link would be
dead) — so always in the first release of Vidzi.

## 7. Commit and push — ask first

Show the user the diff (`Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`) and ask for approval, then:

```bash
git add src-tauri/Cargo.toml src-tauri/Cargo.lock CHANGELOG.md
git commit -m "build: release {VERSION}"
git push origin main
```

## 8. Build the artifact

```bash
pnpm tauri build
```

It takes minutes — use a long timeout or run it in the background. Confirm that
`src-tauri/target/release/bundle/nsis/Vidzi_{NUMERIC_VERSION}_x64-setup.exe` exists and has a fresh
timestamp (installers of older versions stay in that directory). Do not run it.

## 9. Create the GitHub release

```bash
gh release create {VERSION} \
  "src-tauri/target/release/bundle/nsis/Vidzi_{NUMERIC_VERSION}_x64-setup.exe" \
  --repo MarcinSkic/vidzi \
  --target "$(git rev-parse HEAD)" \
  --title "{VERSION}" \
  --notes "$(cat <<'NOTES'
{CHANGELOG_BODY}
NOTES
)"
```

`--notes` is `{CHANGELOG_BODY}` only — no `<div>` header, no Full Changelog line.
`gh release create` creates the tag on GitHub, at the commit given by `--target` (it must be
pushed).

## 10. Sync and report

```bash
git fetch --tags
```

Print the release URL returned by `gh release create`.
