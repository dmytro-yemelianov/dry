# How work is done here

One page. The state is in [status.md](status.md), stage 1, the repairs and their progress in [plan.md](plan.md), the known
defects in [findings.md](findings.md), and the long-term plan in [02-roadmap.md](02-roadmap.md).

## What may be worked on

- Only a card marked `next` or `running` on the board in [status.md](status.md). **One card runs at a time.**
- A frozen or deferred area is not touched, not even to fix a known defect in it. It gets a findings row.
  Only the owner reopens an area.
- A new defect found on the way is a findings row, not extra work. The card's scope does not grow.
- The owner orders the board. Approval of a plan is approval of its board, not of anything outside it.

## A card

A card is a GitHub issue. It states the goal, the files it may change, the tests, and when it is done.
A card that cannot be finished in one pull request is split first, and so is one that covers several
features: one defect, or one feature, is one card.

1. Read the card and the files it names. If something is missing, say so; do not explore to fill the gap.
2. Write the failing test, then the fix.
3. Two failed attempts at the same defect: stop and report.
4. A card that changes behaviour names the `REQ-*` rows of [system.md](system.md) it changes. A new kind of behaviour
   gets its requirement first. A fix takes its finding out of the row and leaves a test there.
5. `crates/core`, `proofs/`, `formal/`, `spec/` and `conformance/` go to `kernel-engineer`, and an
   independent `reviewer` checks the result ([AGENTS.md](../AGENTS.md)).

The steps are run by one tool, which refuses a step whose condition is not met:

```
tools/card.py start ISSUE SLUG           # only a card that is next, in its own worktree; `-`: no issue yet
tools/card.py check                      # every CI step that runs here, the cheap ones first
tools/card.py open --title T --body-file F
tools/card.py wait PR
tools/card.py merge PR --accepted SHA --rounds N    # only the commit the reviewer accepted, all checks green
```

## Checking against something real

- A test that Dry reads its own output correctly does not show that a machine will. A change to import,
  rewrite or emit is compared with a program we did not write: LinuxCNC for RS-274
  (`tools/linuxcnc_motion_diff.py`), and Klipper for printers (`tools/klipper_motion_diff.py`). What
  import and verify say and what a rewrite does is compared on all three firmwares with the machine model
  (`tools/engine_model_diff.py`).
- What a printer firmware does with a command is looked up in the [machine model](../conformance/machine-model/README.md), not
  argued. A card that touches import, verify, rewrite or emit names the rows of its table that it changes or relies on.
  A repair card names the cells that it will turn from `violates` to `agrees` or `unknown`
  (`tools/engine_model_diff.py RUNNER DRY --table`), and its pull request brings the new figures (`--write`).
  A simulator or generator written for one card and thrown away is not evidence: a missing case goes into the
  table or into `cases.py`, where the next card finds it.
- The check must fail on a version known to be wrong. A check that has never failed proves nothing.

## Review

- Before the review the author runs the cheap steps (formatting, `tools/metrics.py check`, `tools/check_system.py`,
  `tools/check_test_weakening.py`), the tests of the changed crates and the build variants of CI
  (`--no-default-features`), makes the generated CLI reference again (`npm run reference` in `docs/site`) when the help
  of a command or a source that `docs/site/reference/generated/manifest.json` lists changed, and lists every route to
  the changed behaviour (commands and flags, bindings, buttons, exports, copies of the code) and every mode (firmware,
  absolute and relative E, with and without a profile). Each has a test or a reason. In #386 and #402 later rounds found
  routes nobody had listed.
- A defect that escapes a second round: stop and report. The next attempt is one rule for all routes.
- The reviewer gives a reproduction for each finding, and someone else repeats it before the fix; what cannot be
  reproduced is marked so, not fixed. The author never accepts their own change.

## Guards

- `tools/check_all.py` runs the steps of CI and stamps the commit, and a push needs the stamp. Run it once, on the
  commit the reviewer accepted, the last one, records included, and again only if that commit changes. Nobody
  commits to a tree while it runs.
- `card.py check` does not start on a machine that is not ready: under 20 GiB free for the tree or for temporary files,
  or a load of twice the processors. `--wait MINUTES` waits for it, `--anyway` starts at once.
- A changed or removed test expectation needs a `Test-change: <test>: <reason>` trailer in its own commit.
- `tools/setup_hooks.sh` makes git enforce both, once per clone.

## The plan of the repairs

- `docs/metrics/plan.json` holds the steps: a stage of the compiler or a cause with its findings, and their cards.
  `tools/metrics.py write` computes [plan.md](plan.md) from it, the findings, the machine model's counts and the gates
  of stage 1 on main. Nobody types that a step is done. A step that `waits` says who decided it and when.
- A finding is repaired when it is `fixed` **and** no wrong answer belongs to it any more. CI refuses `fixed` with a
  count left, an open defect that no step repairs, a finding that leaves the plan, and a running card outside the
  current step. A finding moved to another step still holds back the one it began in. A plan finding is `fixed` only by
  a card of a repair or of a stage step of the plan, or its pull request. Steps are not removed or renamed; an urgent
  card goes into the current step.
- Decided by the owner on 2027-01-01: the order of 2026-12-30, in the next two points, is suspended. Stage 1 of
  [what Dry is](00-vision-and-scope.md) is built by the cards of
  [the plan for a complete file](superpowers/plans/2027-01-01-complete-file.md). Stage 1 is the step `S1`, which is now;
  its state is the six gates on top of [plan.md](plan.md); `P2` to `P9` wait. Each of its cards is a card of `S1`,
  moves no count of the plan unless it says so, and names the gate of stage 1 it serves.
- Decided by the owner on 2026-12-30: after the card that is next then (issue #431), a finding that comes from a part's
  own state is repaired by moving that part (import, verify, rewrite, emit) to the one machine state of
  [ADR 0004](adr/0004-program-ir.md). Only a finding that does not come from a part's own state (F33 and F37, for example)
  is repaired where it is. The steps, findings and counts stay as they are. A card of the move is a card of the step that is now, also when it lowers counts of later steps.
- Five cards of that order change no answer of the engine. Each names its own figure instead, computed by a tool in CI
  and added to [metrics.md](metrics.md) by that card, and its pull request shows that no count of the plan moved. Such a
  card fixes no finding of the plan. What it finds wrong in the machine model, or in the machine state while no part uses
  it, it may repair in the same pull request (F107 in #434); no count of the plan moves by that. They are: the state itself (ADR step 4; differences from the machine model), verify reading it
  (step 5; the findings before and after), the slicer files (files, slicers and differences from Klipper; listed in the
  step that is now while the card runs, and in P8 once merged), the end of the old state (step 9; no old state left) and
  the slicer script (the planted defects that it finds in the slicer files). No other card may claim this.
- A repair card names the count it will lower. If the count did not fall, the card repaired nothing, whatever its tests say:
  stop and report. A finding that is not measured (P6 before emit is compared) first gets a comparison, or a test that failed
  before the repair, named in the pull request. A count of another finding that rose is explained in the pull request.
- Run `tools/metrics.py plan` at the start of a session and after every merge, and give the owner its first lines: the
  gates of stage 1 first, then what is done, what runs now, what is next, what waits, and the wrong answers before and
  after.

## Metrics

[metrics.md](metrics.md) is computed by `tools/metrics.py`; nobody types a figure into it.

- In every card's pull request: add its entry to `docs/metrics/records.json`, with `"pr": null`, then run
  `tools/metrics.py collect`. `card.py merge` writes the review rounds and the full checks into the pull request,
  and the next card's `collect` fills in the number and collects them. CI refuses a page that does not match the files,
  or that lacks an earlier card.
- A defect that a finished card brought in is a findings row, and its number goes into that card's `escaped`, in
  the pull request whose review finds it.
- Open defects of the printing core come before anything frozen. If their number did not fall over the last
  cards, propose to the owner that the next card on the board is one of them. [metrics.md](metrics.md) splits the number:
  the defects on the way from a design to a file, and those in import and rewrite only, whose repair waits.
- Read the page before taking the next card. A missed target is a reason to propose a card, not to widen the
  running one. Targets are changed by the owner. Figures never fail a build, so recording a defect stays free.

## After a merge

Update the board and the findings rows in the same pull request as the change. A finding is `fixed` only with
the number of its card or of its pull request (`fixed, #441`).

## Report

At most 15 lines: card, result (`done`, `blocked`, `stopped`), pull request, step of the plan with its wrong answers
before and after, commands with their results,
new findings, and what was not checked.
