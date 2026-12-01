---
name: github-release
description: "Create a GitHub release for vlc-scrobbler (VLC Tracker). TRIGGER when: user asks to create a release, publish a version, cut a release, 'zrób release', 'utwórz release', 'wydaj wersję'."
---

# GitHub Release Workflow

## 0. Read build documentation

Read `.claude/docs/build.md` for: the GitHub repo, the version marker (`<Version>` in the
`.csproj`), the publish and installer commands, artifact paths and the CHANGELOG location.

**If `.claude/docs/build.md` does not exist — stop immediately and inform the user.**

Read `.claude/skills/github-release/changelog-example.md` for the CHANGELOG format.

All commands run from the repo root (`REPO_ROOT=$(git rev-parse --show-toplevel)`) unless noted.
Make sure you are on `main` with a clean working tree (apart from what this release changes); if
not, stop and ask.

## 1. Determine the previous version

```bash
git tag --sort=-version:refname | head -1
```

If there is no tag (true until the first release made by this skill), take `{PREV_VERSION}` from
the `<Version>` in `VlcTracker.Service/VlcTracker.Service.csproj` and the base for the log from the
last `build: release` commit:

```bash
git log --grep='^build: release' -1 --format=%H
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

## 4. Ask for changelog description

Ask the user for the release description as raw Markdown. Save as `{CHANGELOG_BODY}`.

## 5. Bump the version

- Set `<Version>{NUMERIC_VERSION}</Version>` in `VlcTracker.Service/VlcTracker.Service.csproj`.
- Build once so the MSBuild target regenerates `installer-vars.iss`:
  ```bash
  cd VlcTracker.Service && dotnet build -c Release
  ```
  Verify `installer-vars.iss` now contains `{NUMERIC_VERSION}`.

## 6. Update CHANGELOG.md

If `CHANGELOG.md` does not exist, create it. Otherwise confirm its first `## v` heading matches
`{PREV_VERSION}`. Prepend:

```markdown
<div align="right">

## {VERSION} ({TODAY_DATE})

</div>

{CHANGELOG_BODY}

**Full Changelog**: https://github.com/MarcinSkic/vlc-scrobbler/compare/{PREV_VERSION}...{VERSION}

```

Omit the Full Changelog line when `{PREV_VERSION}` has no tag on GitHub (the compare link would be
dead).

## 7. Commit and push — ask first

Show the user the diff (`.csproj`, `installer-vars.iss`, `CHANGELOG.md`) and ask for approval, then:

```bash
git add VlcTracker.Service/VlcTracker.Service.csproj VlcTracker.Service/installer-vars.iss CHANGELOG.md
git commit -m "build: release {VERSION}"
git push origin main
```

## 8. Build the artifacts

Use the publish and installer commands from build.md (from `VlcTracker.Service/`). Confirm that the
installer `bin/Installer/VlcTrackerInstaller-{NUMERIC_VERSION}.exe` exists and has a fresh
timestamp.

## 9. Create the GitHub release

```bash
gh release create {VERSION} \
  "VlcTracker.Service/bin/Installer/VlcTrackerInstaller-{NUMERIC_VERSION}.exe" \
  --title "{VERSION}" \
  --notes "$(cat <<'NOTES'
{CHANGELOG_BODY}
NOTES
)"
```

`--notes` is `{CHANGELOG_BODY}` only — no `<div>` header, no Full Changelog line.
`gh release create` creates the tag on GitHub.

## 10. Sync and report

```bash
git fetch --tags
```

Print the release URL returned by `gh release create`.
