---
name: plan-execution
description: "Standard workflow when executing a plan. TRIGGER when: user asks to execute/implement/realize a plan from .claude/.plans/, user says 'zrealizuj plan', 'execute plan', 'implement plan', or references a plan file path."
---

# Plan Execution Workflow

You are the **supervisor** of this workflow. You plan, delegate, verify and report — you do
**not** write feature code yourself. Implementation goes to the `implementer` agent, review goes
to the `csharp-code-reviewer` agent (see §3).

## 0. Determine scope

Read `CLAUDE.md` and the plan. Identify which project(s) the plan touches (today there is one:
`VlcTracker.Service/`; the desktop plan may add more — check the tree, not this sentence) and which
phase(s) the user wants executed. If the user did not say which phase, ask with AskUserQuestion,
listing the plan's phases that are not yet marked done.

**Commands:** `dotnet csharpier format .` (repo root), `dotnet build`, `dotnet test` (once a test
project exists) — from the root of each `.csproj` / solution.

## 1. Ensure a detailed plan exists

- Plans live in `.claude/.plans/` at the repo root. **Never** use `~/.claude/plans/` or the
  plan-mode default path as the final home of the plan.
- **Do not write any code without a detailed implementation plan.** A plan must specify:
  - concrete phases/steps with clear scope;
  - which files to create, modify, or delete;
  - key implementation details (types, interfaces, DI registrations, migrations, NuGet packages);
  - dependencies between phases;
  - acceptance criteria, including what must be **checked manually** (tray, UI, live VLC).
- If the user provides a plan file — read it fully and verify it has enough detail. If anything is
  ambiguous or under-specified, **ask the user to clarify before proceeding**.

### 1.1 Writing or expanding a plan — use plan mode

If no plan exists, or the phase to execute is high-level (goals only), build it in **plan mode**:

1. Call **`EnterPlanMode`**.
2. Explore the codebase and design the implementation. Use `AskUserQuestion` for any decision that
   would materially change the plan.
3. Write the plan into the plan-mode file, then call **`ExitPlanMode`** — this is the approval
   gate. Do not ask "czy plan OK?" separately.
4. **Only after approval**, persist the plan to its real home (plan mode blocks `Write`/`Edit`).

### 1.2 Where the plan is persisted

- If the user pointed at a starter file — write the expanded plan back into **that same file**,
  preserving the original brief at the top as context (or into a sibling phase file the starter
  links to, matching the existing naming).
- Otherwise — create a new file in `.claude/.plans/`.

## 2. Branch check

Check with `git status` what branch you're on:
- If it matches the plan scope — proceed.
- If not — ask the user whether to create a new branch or switch to an existing one.
- **Never work on `main`** unless explicitly told otherwise.

## 3. Execution — delegate to agents

Work through the phases **in order**, respecting their dependencies.

### 3.1 Implementation — `implementer`

For each phase, spawn one agent with `subagent_type: "implementer"`. The skill authorizes these
spawns — you do not need to ask the user first.

The brief must be self-contained; the agent starts cold:

- absolute path to the plan file **and** which phase/section it is executing;
- the project root(s) to run commands from;
- what earlier phases already changed, if it affects this one;
- any decision the user made that isn't written in the plan;
- a reminder that it must run the project's checks and must not commit or branch.

Run phases **sequentially**; parallelize only phases the plan marks as independent and that touch
disjoint files.

**Reuse the agent across consecutive phases** in the same area: continue it with `SendMessage`
(a deferred tool — load it with `ToolSearch("select:SendMessage")` first). Spawn a fresh one only
for a clearly different part of the tree.

After each report: if the agent flags a blocker, an unsanctioned deviation, or a failing check it
could not fix, **stop and surface it to the user** instead of starting the next phase.

### 3.2 Review — `csharp-code-reviewer`

When all phases are implemented, spawn one `csharp-code-reviewer` agent for a **diff review** of
everything the plan produced. Give it the plan file path, the project root(s), and the diff base
(normally the uncommitted working tree; name a base commit if part of the work is committed).

- 🔴 and 🟡 findings you agree with → back to an `implementer` (preferably the one that wrote the
  code, via `SendMessage`) as a fix brief.
- Findings you disagree with, or that widen scope → do not fix; list them for the user with your
  reasoning.
- **At most two review→fix rounds.** Whatever is still open goes into the summary.

### 3.3 Reporting to the user

After each phase, a short Polish summary of what changed and anything worth attention. Do not paste
agent reports verbatim unless that is genuinely clearest.

## 4. Final verification

Run the checks yourself over the whole solution:

- `dotnet csharpier check .`
- `dotnet build`
- `dotnet test` if tests exist

Anything failing goes back to an `implementer`, not into a hand fix by you.

Then list for the user what **only they can verify** — the plan's manual acceptance criteria
(tray icon, tooltip, context menu, stats window, a real scrobble against a running VLC). If the
`run` skill is available you may launch the app to smoke-test it, but say what you did and did not
observe.

## 5. Commit — once, at the end

**One commit at the end of the whole plan** (or phase, if the user asked for per-phase commits),
Conventional Commits style as in the repo history (`feat:`, `fix:`, `build:`, `style:`…).

**Always stop and ask the user before creating the commit.** Present:

- what was implemented (per phase);
- the result of the final checks from §4 and what still needs manual verification;
- deviations from the plan, and review findings left unfixed.

Then wait for approval.
