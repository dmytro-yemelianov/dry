#!/usr/bin/env python3
"""Quality and pace of the work, computed the same way every time.

  tools/metrics.py plan      print where the plan is: stage 1, done, now, next, what waits, and what each step has changed
  tools/metrics.py report    print the figures
  tools/metrics.py write     regenerate docs/metrics.md and docs/plan.md
  tools/metrics.py check     fail when the pages, the plan, the records or the board do not agree (runs in CI)
  tools/metrics.py collect   refresh docs/metrics/github.json from GitHub, and write into records.json the numbers that
                             cards did not know (needs gh and a fetched main; the only network step)

Every figure comes from files in the repository: docs/findings.md, docs/status.md, docs/system.md, the slicer corpus
manifest, tools/stage1_gates.py (which gates are built), docs/metrics/records.json (one entry a card) and
docs/metrics/github.json. `collect` adds merged
pull requests and never changes a value it already has, so an old figure cannot move. A record holds no number while its
pull request is its own card's (`"pr": null`); `collect` writes it in once that pull request is merged.
Same files, same output. A missed target is shown and never fails `check`: writing down a defect must
stay free. Exit: 0 ok, 1 a check failed, 2 usage or environment error.
"""
import ast
import base64
import json
import re
import statistics
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from stage1_gates import GATES  # noqa: E402

GATES_STEP = "the gates of stage 1"   # the step of ci.yml that computes them
GATES_FILE = "tools/stage1_gates.py"
FINDINGS, STATUS, PAGE = "docs/findings.md", "docs/status.md", "docs/metrics.md"
SYSTEM = "docs/system.md"
RECORDS, GITHUB = "docs/metrics/records.json", "docs/metrics/github.json"
ENGINE_MODEL = "docs/metrics/engine_model.json"  # written by tools/engine_model_diff.py --write
PLAN, PLAN_PAGE = "docs/metrics/plan.json", "docs/plan.md"  # the steps, typed by hand; and where they are, computed
CORPUS = "conformance/slicer-corpus/MANIFEST.json"
LAST = 5   # pace and review are read over the latest cards, so that an old habit does not hide a change
GH_TIMEOUT = 60   # seconds for one call
STATES = ("open", "deferred", "frozen", "disabled", "fixed")
KINDS = ("defect", "gap", "test", "unknown")
CARD_STATES = ("done", "next", "running", "waits", "blocked")


ITEM = r"(?:SYS|ST|REQ)-\d{2}"
CARD = r"#\d+|-"   # "-": a card the owner has decided, before its issue exists
COLUMNS = {r"F\d+": 6, CARD: 3, ITEM: 6}   # of a findings row, a board row and a row of docs/system.md
# A place in findings.md without one of these folders is in crates/core.
OUTSIDE = re.compile(r"(crates/(?!core/)|(containers|deploy|docs|functions|integrations|py|sdk|services|tools|web)/)")
# A name in backticks that is a file, as `verify.rs`, `gcode/lift.rs`, `gcode.rs:699` or `gcode.rs:10-20`; the group is the path.
FILE = re.compile(r"((?:[\w.-]+/)*[\w-][\w.-]*\.[A-Za-z]\w*)(?::\d+(?:-\d+)?)?")


def table(text, first):
    """Rows of a markdown table whose first cell matches `first`. A `\\|` is part of a cell."""
    return [cells for _, cells in split(text) if is_row(cells, first)]


def is_row(cells, first):
    return len(cells) == COLUMNS[first] and re.fullmatch(first, cells[0]) is not None


def split(text):
    return [(line, [c.strip() for c in re.split(r"(?<!\\)\|", line)[1:-1]]) for line in text.splitlines()]


def unread(text, first):
    """Table lines that are neither a header, a separator nor a row `table` reads."""
    lines, out = split(text), []
    for i, (line, cells) in enumerate(lines):
        if line.count("|") < 2 or is_row(cells, first) or not line.strip(" |:-"):
            continue
        if i + 1 < len(lines) and "|" in lines[i + 1][0] and not lines[i + 1][0].strip(" |:-"):
            continue
        out.append(line[:60])
    return out


def findings(text):
    return [{"id": r[0], "kind": r[1], "where": r[3], "evidence": r[-2], "state": re.split(r"[ ,;]", r[-1])[0], "note": r[-1]}
            for r in table(text, r"F\d+")]


def board(text):
    """-> [{issue, state, pr}]"""
    out = []
    for r in table(text, CARD):
        if not r[-1].strip("-:"):   # a separator line with one dash a cell
            continue
        pr = re.search(r"#(\d+)", r[-1])
        out.append({"issue": int(r[0][1:]) if r[0] != "-" else None, "state": re.split(r"[ ,;]", r[-1])[0], "pr": int(pr[1]) if pr else None})
    return out


def requirements(text):
    """-> [{id, tests, findings}] of the REQ rows of docs/system.md; tools/check_system.py checks the names."""
    return [{"id": r[0], "tests": re.findall(r"`([^`]+)`", r[4]), "findings": re.findall(r"F\d+", r[5])}
            for r in table(text, ITEM) if r[0].startswith("REQ-")]


def is_core(finding):
    places = re.findall(r"`([^`]+)`", finding["where"])
    return not places or any(not OUTSIDE.match(p) for p in places)


def in_rewrite_only(finding):
    """Whether every file that the finding names is of import and rewrite: `gcode.rs` or under `gcode/`, not `emit/gcode.rs`."""
    files = [m[1].removeprefix("crates/core/src/") for m in map(FILE.fullmatch, re.findall(r"`([^`]+)`", finding["where"])) if m]
    return bool(files) and all(f == "gcode.rs" or f.startswith("gcode/") for f in files)


def load(root=ROOT):
    def read(name):
        return (Path(root) / name).read_text(encoding="utf-8")

    log, status, system = read(FINDINGS), read(STATUS), read(SYSTEM)
    return {"findings": findings(log), "board": board(status), "status_lines": len(status.splitlines()),
            "unread": [f"{FINDINGS}: {x}" for x in unread(log, r"F\d+")] + [f"{STATUS}: {x}" for x in unread(status, CARD)]
            + [f"{SYSTEM}: {x}" for x in unread(system, ITEM)],
            "requirements": requirements(system),
            "corpus": json.loads(read(CORPUS))["files"], "cards": json.loads(read(RECORDS))["cards"],
            "github": json.loads(read(GITHUB)), "engine_model": json.loads(read(ENGINE_MODEL)), "plan": json.loads(read(PLAN))}


def rounds(card, github):
    """Review rounds: from the pull request, where card.py merge writes them, else from the record."""
    return github["pull_requests"].get(str(card["pr"]), {}).get("review_rounds") or card.get("review_rounds")


def is_reproduced(finding):
    text = finding["evidence"].lower()
    return re.search(r"\breproduced\b", text) is not None and "not reproduced" not in text


def differences(model):
    """-> {finding: wrong answers it has a part in}. One answer may be here for several findings."""
    out = Counter()
    for name, number in model["known"].items():
        found = re.search(r"\bF\d+\b", name)
        if not found:
            raise ValueError(f"{ENGINE_MODEL}: no finding in '{name}'")
        out[found[0]] += number
    return out


def enough_files(corpus):
    return len(corpus) >= 20 and len({f["slicer"].split()[0] for f in corpus}) >= 3


def baseline(d):
    """What the plan started from -> (pull request, wrong answers, steps): the first merge that had a plan, as `collect`
    saved it for good. Before that merge it is what the files say now."""
    saved = [(p["merged"], int(n)) for n, p in d["github"]["pull_requests"].items() if p.get("plan")]
    if saved:
        first = min(saved)[1]
        return first, d["github"]["pull_requests"][str(first)]["engine"], d["github"]["pull_requests"][str(first)]["plan"]
    return None, engine_of(d["engine_model"]), outline(d["plan"])


def engine_of(model):
    return {"programs": model.get("programs"), "wrong": model.get("wrong"), "findings": dict(sorted(differences(model).items()))}


def outline(steps):
    return [{k: s[k] for k in ("id", "kind", "findings")} for s in steps["steps"]]


def step_of(steps):
    return {f: s["id"] for s in steps for f in s["findings"]}


def plan(d):
    """-> the steps with what the files say of them. Nobody types that a step is done."""
    state = {f["id"]: f["state"] for f in d["findings"]}
    on_board = {c["issue"]: c["state"] == "done" for c in d["board"]}   # an old card may have left it, its record stays
    merged = {c["issue"] for c in d["cards"] if on_board.get(c["issue"], True)} | {i for i, done in on_board.items() if done}
    left, (_, start, began) = differences(d["engine_model"]), baseline(d)
    began_in = step_of(began)
    out, now = [], False
    for step in d["plan"]["steps"]:
        ids = step["findings"] + [f for f, s in began_in.items() if s == step["id"] and f not in step["findings"]]   # moved away: still its work
        still = [f for f in ids if state.get(f) != "fixed" or left[f]]
        cards = [c for c in step["cards"] if c in merged]
        done = {"repair": bool(ids), "measure": True, "corpus": enough_files(d["corpus"]), "later": False,
                "stage": all(built and n in d["github"]["main_ci"].get("built", []) for n, _, built in GATES)
                and d["github"]["main_ci"].get("gates") == "success"}[step["kind"]]
        done = done and not still and bool(cards) and len(cards) == len(step["cards"])
        first, measured = [f for f in ids if f in start["findings"]], [f for f in ids if f in start["findings"] or left[f]]
        waits = not done and "waits" in step
        state_of = "done" if done else "waits" if waits else "next" if now else "**now**"
        out.append({**step, "all": ids, "still": still, "merged": cards, "done": done, "state": state_of,
                    "start": sum(start["findings"].get(f, 0) for f in ids) if first else None,
                    "left": sum(left[f] for f in ids) if measured else None, "unmeasured": [f for f in ids if f not in measured]})
        now = now or not (done or waits)
    return out


def plan_problems(d):
    out, steps, left = [], d["plan"]["steps"], differences(d["engine_model"])
    state = {f["id"]: f["state"] for f in d["findings"]}
    began = baseline(d)[2]
    began_in, now_in = step_of(began), {s["id"]: s["kind"] for s in steps}
    out += [f"step {s['id']} was in the plan as '{s['kind']}' and is '{now_in.get(s['id'], 'gone')}'" for s in began if now_in.get(s["id"]) != s["kind"]]
    out += [f"step {s['id']}: a step that measures cannot be added to the plan" for s in steps if s["kind"] == "measure" and s["id"] not in {b["id"] for b in began}]
    listed = {i for s in steps if s["kind"] in ("repair", "stage") for i in s["cards"]}
    ours = {n for c in d["cards"] if c["issue"] in listed for n in (c["issue"], c["pr"])}
    out += [f"{f['id']} is in the plan and '{f['note']}', but that is not a card of a repair or a stage of the plan, nor its pull request" for f in d["findings"]
            if f["state"] == "fixed" and f["id"] in step_of(steps) and not ours & {int(n) for n in re.findall(r"#(\d+)", f["note"])[:1]}]
    out += [f"{i} is marked fixed, but {left[i]} answers of the engine are still wrong because of it ({ENGINE_MODEL})"
            for i in state if state[i] == "fixed" and left[i]]
    for what, listed in (("step ", [s["id"] for s in steps]), ("", [f for s in steps for f in s["findings"]]), ("card #", [c for s in steps for c in s["cards"]])):
        out += [f"{what}{x} is in the plan more than once" for x in sorted({x for x in listed if listed.count(x) > 1})]
    placed = {f for s in steps for f in s["findings"]}
    out += [f"{f} is in the plan but not in {FINDINGS}" for f in sorted(placed - set(state))]
    must = set(open_defects(d["findings"])) | {f for f in left if left[f]} | set(began_in)
    out += [f"{f} is an open defect, makes answers wrong or was in the plan, but no step of {PLAN} has it" for f in sorted(must - placed)]
    out += [f"step {s['id']}: `waits` is not 'who, YYYY-MM-DD'" for s in steps
            if "waits" in s and not (isinstance(s["waits"], str) and re.fullmatch(r"[^,]+, \d{4}-\d{2}-\d{2}", s["waits"]))]
    for s in steps:
        if (s["kind"] == "repair") != bool(s["findings"]):
            out.append(f"step {s['id']}: a step has findings if and only if it is a repair")
        if s["kind"] != "measure":
            out += [f"step {s['id']}: card #{c} is older than the plan" for c in s["cards"] if c < d["plan"]["first_card"]]
    now = next((s for s in plan(d) if s["state"] == "**now**"), None)
    out += [f"card #{c['issue']} is {c['state']}, but {PLAN} does not have it in the step that is now ({now and now['id']})" for c in d["board"]
            if c["state"] in ("next", "running") and c["issue"] is not None and c["issue"] not in (now or {"cards": []})["cards"]]
    return out


def total(wrong):
    return "not measured" if wrong is None else str(sum(wrong.values()))


def parts(wrong):
    return "not measured" if wrong is None else ", ".join(f"{part} {number}" for part, number in wrong.items()) or "0"


def numbered(gates):
    """'gate 4', 'gates 4 and 6'."""
    *first, last = [str(n) for n in gates]
    return f"gates {', '.join(first)} and {last}" if first else f"gate {last}"


def stage_of(d):
    """-> (the line of stage 1, {built gate: its state}). The run on main says nothing of a gate that was not built at its
    commit. CI runs the gates in one step, so a failure names none."""
    ci = d["github"]["main_ci"]
    said = ci.get("gates")
    has = [n for n, _, built in GATES if built]
    ran = [n for n in has if said is not None and n in ci.get("built", [])]
    new = [n for n in has if n not in ran]
    clauses, states = [], {n: "has not run on main yet" for n in new}
    if ran:
        if said == "success":
            clauses.append(f"{numbered(ran)} {'hold' if len(ran) > 1 else 'holds'} on main ({ci['commit']})")
            states |= dict.fromkeys(ran, "holds on main")
        else:
            clauses.append(f"the CI step of {numbered(ran)} did not pass on main ({ci['commit']}: {said})")
            states |= dict.fromkeys(ran, "its CI step did not pass on main")
    if new:
        clauses.append(f"{numbered(new)} {'have' if len(new) > 1 else 'has'} not run on main yet")
    rest = [n for n, _, built in GATES if not built]
    if rest:
        clauses.append(f"{numbered(rest)} {'are' if len(rest) > 1 else 'is'} not built")
    return "; ".join(clauses) + ".", states


def waiting(steps):
    """'P2, P3 since 2027-01-01 (owner)': the steps that wait, by who decided it and when."""
    by = {}
    for s in steps:
        if s["state"] == "waits":
            by.setdefault(str(s["waits"]), []).append(s["id"])   # not text: `check` refuses it
    said = []
    for waits, ids in by.items():
        who, _, since = waits.rpartition(", ")
        said.append(f"{', '.join(ids)} since {since} ({who})")
    return "; ".join(said) or "nothing"


def render_plan(d):
    steps, (since, start, began), model = plan(d), baseline(d), engine_of(d["engine_model"])
    began_in = step_of(began)
    ids, open_ = set(began_in) | {f for s in steps for f in s["findings"]}, {f for s in steps for f in s["still"]}
    todo = [s for s in steps if s["state"] not in ("done", "waits")] + 2 * [{"id": "", "what": "nothing"}]
    stage, gate_states = stage_of(d)
    placed = step_of(d["plan"]["steps"])
    moved = [f"{f} from {s} to {placed.get(f)}" for f, s in began_in.items() if placed.get(f) != s]
    outside = [f["id"] for f in d["findings"] if f["state"] == "open" and f["id"] not in ids]
    prs = d["github"]["pull_requests"]
    lines = ["# Plan: stage 1, then the repairs", "",
             "Generated by `tools/metrics.py write` from `metrics/plan.json`; do not edit. `tools/metrics.py plan` prints it.", "",
             f"- **Stage 1:** {stage}",
             f"- **Done:** {sum(s['done'] for s in steps)} of {len(steps)} steps; {len(ids - open_)} of {len(ids)} findings of the plan repaired.",
             f"- **Now:** {todo[0]['id']} {todo[0]['what']}.",
             f"- **Next:** {todo[1]['id']} {todo[1]['what']}.",
             f"- **Waiting:** {waiting(steps)}.",
             f"- **Wrong answers of the engine:** {total(start['wrong'])} at the start ({f'after #{since}' if since else 'now'}), {total(model['wrong'])} now.",
             "", "| Gate | What | State |", "|---|---|---|",
             *[f"| {n} | {what} | {gate_states.get(n, 'not built')} |" for n, what, _ in GATES],
             "",
             "| Compared on | Programs | Wrong answers by part |", "|---|---|---|",
             f"| the start | {start['programs']} | {parts(start['wrong'])} |", f"| now | {model['programs']} | {parts(model['wrong'])} |", "",
             "Compare the two only for the same number of programs and the same parts: more programs, or a part or finding that was not",
             "measured before, raise the number without a new defect, and fewer programs lower it without a repair.", "",
             "| Step | What | Cards | Repaired | Share of the wrong answers, start | Now | Still open | State |", "|---|---|---|---|---|---|---|---|"]
    for s in steps:
        cards = ", ".join(f"#{c}" + (" done" if c in s["merged"] else "") for c in s["cards"]) or "none yet"
        none = "not measured" if s["kind"] == "repair" else ""
        first, last = (none if s[k] is None else s[k] for k in ("start", "left"))
        still = ", ".join(f + (" (not measured)" if f in s["unmeasured"] else "") for f in s["still"])
        lines.append(f"| {s['id']} | {s['what']} | {cards} | {len(s['all']) - len(s['still'])} of {len(s['all'])} | {first} | {last} | {still} | {s['state']} |")
    lines += ["", "A wrong answer: import, rewrite or verify says or writes for a generated program, on one firmware, something that the",
              "[machine model](../conformance/machine-model/README.md) contradicts, or states as certain what nobody can know. Each is counted",
              "once in the total. In the table it counts for every finding that makes it wrong, so the steps add up to more. The programs are",
              "awkward on purpose: the number does not say how often a real file is affected, only whether a repair repaired anything.", "",
              "A finding is repaired if it is `fixed` in [findings.md](findings.md) **and** no wrong answer belongs to it any more. One that is not",
              "measured rests on its test alone. A `repair` step is done if its findings, those it began with included, are repaired and its cards merged.",
              "A `stage` step is done when every gate of stage 1 is built, has run on main in a CI step that passed, and its cards are merged.",
              "A step that `waits` is set aside: it is neither now nor next.", "",
              f"Moved since the start: {', '.join(moved) or 'none'}.", "",
              f"Open and in no step, because they are gaps, tests or questions: {', '.join(outside) or 'none'}.", "",
              "## What each card changed", "", "| Card | Defects found | Defects fixed | Wrong answers after it |", "|---|---|---|---|"]
    for c in d["cards"][-10:]:
        p = prs.get(str(c["pr"]))   # none for a card without a number
        if p is None:
            lines.append(f"| #{c['issue']} |  |  | not merged when this was written |")
            continue
        after = (p.get("engine") or {}).get("wrong")
        lines.append(f"| #{c['issue']} | {', '.join(p.get('found') or []) or 0} | {', '.join(p.get('fixed') or []) or 0} "
                     f"| {total(after)}{'' if after is None else ': ' + parts(after)} |")
    return "\n".join(lines) + "\n"


def problems(d):
    """What makes the figures untrustworthy. A bad figure is not a problem; a missing one is."""
    out = [f"a table row is not understood: {x}" for x in d["unread"]]
    ids = [f["id"] for f in d["findings"]]
    out += [f"{i} is used twice in {FINDINGS}" for i in sorted({i for i in ids if ids.count(i) > 1})]
    for f in d["findings"]:
        if f["state"] not in STATES:
            out.append(f"{f['id']}: unknown state '{f['note']}'")
        if f["kind"] not in KINDS:
            out.append(f"{f['id']}: unknown kind '{f['kind']}'")
        if f["state"] == "fixed" and not re.search(r"#\d+", f["note"]):
            out.append(f"{f['id']} is fixed without a pull request or card number")
    if d["status_lines"] > 60:
        out.append(f"{STATUS} has {d['status_lines']} lines, at most 60")
    for c in d["board"]:
        if c["state"] not in CARD_STATES:
            out.append(f"card #{c['issue']}: unknown state '{c['state']}'")
        if c["state"] == "done" and c["issue"] is None:
            out.append("a card without an issue is done")
    if sum(c["state"] in ("next", "running") for c in d["board"]) > 1:
        out.append("more than one card is next or running")
    issues = [c["issue"] for c in d["board"] if c["issue"] is not None]
    out += [f"card #{i} is on the board twice" for i in sorted({i for i in issues if issues.count(i) > 1})]
    recorded = [(c["issue"], c["pr"]) for c in d["cards"]]
    unnumbered = [i for i, p in recorded if p is None]
    if len(unnumbered) > 1:   # one is the card of this very pull request
        out.append(f"cards {', '.join(f'#{i}' for i in unnumbered)} have no pull request number and only one may: run tools/metrics.py collect, "
                   f"and type into {RECORDS} the number of one that it does not find")
    out += [f"#{p} is the pull request of two cards" for p in sorted({p for i, p in set(recorded) if p and len({j for j, q in recorded if q == p}) > 1})]
    out += [f"card #{i} is recorded twice for {f'#{p}' if p else 'no number'}" for i, p in sorted(set(recorded), key=lambda r: (r[0], r[1] or 0))
            if recorded.count((i, p)) > 1]
    for c in d["board"]:   # a row that gives no number needs only a record of the card
        if c["state"] == "done" and (c["issue"] is not None or c["pr"]) and not any(i == c["issue"] and c["pr"] in (None, p) for i, p in recorded):
            number = f" (#{c['pr']})" if c["pr"] else ""
            out.append(f"card #{c['issue']}{number} is done but has no entry in {RECORDS}")
    for c in d["cards"]:
        merged = str(c["pr"]) in d["github"]["pull_requests"]
        said = c.get("review_rounds")
        if not (said is None or (type(said) is int and said >= 1)):
            out.append(f"card #{c['issue']}: review_rounds must be 1 or more, or null when not known")
        if merged and rounds(c, d["github"]) is None and "review_rounds" not in c:
            out.append(f"card #{c['issue']}: #{c['pr']} was merged without its review rounds; add review_rounds to its record")
        for f in c.get("escaped", []):
            if f not in ids:
                out.append(f"card #{c['issue']}: escaped defect {f} is not in {FINDINGS}")
    out += plan_problems(d)
    late = [f"#{c['pr']}" for c in d["cards"] if c["pr"] and str(c["pr"]) not in d["github"]["pull_requests"]]
    late += [f"card #{i}" for i in unnumbered[:1]]   # two without a number are said above
    if len(late) > 1:   # one is the card of this very pull request
        out.append(f"{GITHUB} lacks {', '.join(late)}: run tools/metrics.py collect")
    return out


def open_defects(log):
    """The defects the milestone counts: known, reproduced and still open."""
    return [f["id"] for f in log if f["kind"] == "defect" and f["state"] == "open" and is_reproduced(f)]


def minutes(a, b):
    t = [datetime.fromisoformat(x.replace("Z", "+00:00")) for x in (a, b)]
    return (t[1] - t[0]).total_seconds() / 60


def defects(log):
    return {f["id"]: f["state"] for f in findings(log) if f["kind"] == "defect"}


def changes(before, after):
    """The defects a change of the findings log recorded as found and as fixed; not known where the log began."""
    if before is None:
        return {"found": None, "fixed": None}
    old, new = defects(before), defects(after)
    order = sorted(new, key=lambda i: int(i[1:]))
    return {"found": [i for i in order if i not in old], "fixed": [i for i in order if new[i] == "fixed" != old.get(i)]}


def full_checks(body):
    """What card.py merge wrote about the runs of the full check, or None."""
    said = re.search(r"(?m)^Full-checks: (\d+), (\d+) passed(?:, (\d+) on a machine that was not ready)?\r?$", body)
    return {k: int(v) for k, v in zip(("run", "passed", "not_ready"), said.groups()) if v} if said else None


def known_of(values, cards, figure):
    """`figure` over the values that are known, of one for each card."""
    have = [v for v in values if v is not None]
    if not have:
        return "not known"
    return figure(have) + (f" ({len(have)} of {cards} cards known)" if len(have) < cards else "")


def median(values):
    return round(statistics.median(values)) if values else None


def figures(d):
    """-> [(group, name, value, target, met)]; met is None when there is no target or no data."""
    gh, prs = d["github"], d["github"]["pull_requests"]
    cards = sorted((c for c in d["cards"] if str(c["pr"]) in prs), key=lambda c: (prs[str(c["pr"])]["merged"], c["pr"]))
    merged = [prs[str(c["pr"])] for c in cards]
    recent, n = merged[-LAST:], f"last {min(LAST, len(merged))} cards"
    out = []

    def add(group, name, value, target="", met=None):
        out.append((group, name, value, target, met))

    bad = open_defects(d["findings"])
    add("Quality", "Known, reproduced, still open defects", f"{len(bad)}" + (f" ({', '.join(bad)})" if bad else ""),
        "0", not bad)
    waits = [f["id"] for f in d["findings"] if f["id"] in bad and in_rewrite_only(f)]
    for name, ids in (("Of them, on the way from a design to a file", [i for i in bad if i not in waits]),
                      ("Of them, in import and rewrite only, whose repair waits", waits)):
        add("Quality", name, f"{len(ids)}" + (f" ({', '.join(ids)})" if ids else ""))
    if len(merged) > LAST:   # against the state just before the latest cards
        change = len(bad) - merged[-LAST - 1]["open_defects"]
        add("Quality", f"Change of the number of open defects over the {n}", f"{change:+d}", "below 0", change < 0 or not bad)
    unproved = [f["id"] for f in d["findings"] if f["state"] == "open" and f["id"] not in bad]
    add("Quality", "Other open findings (gaps, tests, not reproduced)", str(len(unproved)))
    add("Quality", "Fixed findings", str(sum(f["state"] == "fixed" for f in d["findings"])))
    still_open = {f["id"] for f in d["findings"] if f["state"] == "open"}
    held = [r for r in d["requirements"] if r["tests"] and not still_open & set(r["findings"])]
    add("Quality", "Requirements with a test and no open finding, of all", f"{len(held)} of {len(d['requirements'])}")
    linked = {f for r in d["requirements"] for f in r["findings"]}
    loose = [f["id"] for f in d["findings"] if f["state"] == "open" and is_core(f) and f["id"] not in linked]
    add("Quality", "Open core findings not linked to a requirement", f"{len(loose)}" + (f" ({', '.join(loose)})" if loose else ""))
    files = d["corpus"]
    slicers = sorted({f["slicer"].split()[0] for f in files})
    printers = sorted({f["printer_profile"] for f in files})
    add("Quality", "Slicer files checked", str(len(files)), "20", len(files) >= 20)
    add("Quality", "Slicers they come from", f"{len(slicers)} ({', '.join(slicers)})", "3", len(slicers) >= 3)
    add("Quality", "Printers they are for", f"{len(printers)}", "3", len(printers) >= 3)
    for part, tally in d["engine_model"]["cells"].items():
        said = ", ".join(f"{tally[state]} {word}" for state, word in (
            ("agrees", "agree"), ("unknown", "honestly unknown"), ("violates", "violate a finding")))
        add("Quality", f"Machine model: {part} compared", f"{sum(tally.values()) - tally['not checked']} of {sum(tally.values())}: {said}")
    state = d["engine_model"]["state"]
    add("Quality", "Machine state (ADR 0004, used by no part yet): differences from the machine model",
        f"{sum(state['differences'].values())} on {state['lines']} lines ({parts(state['differences'])})", "0",
        not any(state["differences"].values()))
    limits = d["engine_model"]["limits"]
    guessed = sum(n for state, n in limits.items() if state.startswith("guessed"))
    silent = limits["guessed: pass, nothing reported"]
    add("Quality", "Machine model: broken limits that Dry judges",
        f"{limits['broken'] + limits['MISSED']}: {limits['MISSED']} pass unseen; {limits['false']} false alarms", "0 unseen",
        not limits["MISSED"])
    add("Quality", "Machine model: limits judged though nobody can know",
        f"{guessed}: {silent} pass with nothing reported up to there", "0 of these", not silent)
    add("Quality", "Machine model: wrong on a line that import reports, so counted as honest",
        f"{limits['reported: MISSED']} broken limits pass, {limits['reported: false']} false alarms")
    jobs = gh["main_ci"]["jobs"]
    klipper = [c for n, c in sorted(jobs.items()) if n.startswith("klipper")]
    add("Quality", "Klipper reads the files the same before and after a rewrite, on main",
        klipper[0] if klipper else "not run", "success", klipper == ["success"])
    loose = sorted(n for n, c in jobs.items() if n not in gh["required_checks"] and c != "skipped")
    add("Quality", "Jobs of ci.yml that do not block a merge", f"{len(loose)}" + (f": {'; '.join(loose)}" if loose else ""),
        "0", not loose)
    known = [r for r in (rounds(c, gh) for c in cards[-LAST:]) if r]
    add("Quality", f"Cards accepted in the first review, {n}", f"{known.count(1)} of {len(known)}")
    add("Quality", f"Review rounds a card, average, {n}", f"{sum(known) / len(known):.1f}" if known else "no data")
    escaped = [f for c in d["cards"] for f in c.get("escaped", [])]
    add("Quality", "Recorded defects that a finished card brought in", str(len(escaped)), "0", not escaped)

    for key in ("found", "fixed"):
        lists = [p.get(key) for p in recent]
        add("Quality", f"Defects {key}, {n}", known_of(lists, len(recent), lambda v: str(sum(map(len, v)))))
    add("Quality", f"Defects brought in, {n}", str(sum(len(c.get("escaped", [])) for c in cards[-LAST:])))

    days = {p["merged"][:10] for p in merged}
    add("Pace", "Cards merged", f"{len(merged)} on {len(days)} day{'s' * (len(days) != 1)}")
    add("Pace", f"First commit to merge, median, {n}", f"{median([minutes(p['first_commit'], p['merged']) for p in recent])} min")
    wait = median([minutes(p["opened"], p["merged"]) for p in recent])
    add("Pace", f"Pull request open to merge, median, {n}", f"{wait} min", "10 min", None if wait is None else wait <= 10)
    if recent and recent[-1]["runs"]:
        slow = max(recent[-1]["runs"], key=lambda r: (r["seconds"], r["workflow"]))
        add("Pace", "Slowest workflow on the latest pull request", f"{slow['workflow']}, {round(slow['seconds'] / 60)} min")
    clean = [p for p in merged if all(r["conclusion"] != "failure" for r in p["runs"])]
    add("Pace", "Pull requests with no failed CI run", f"{len(clean)} of {len(merged)}", "all", len(clean) == len(merged))
    runs = [p["full_checks"]["run"] if p.get("full_checks") else None for p in recent]
    add("Pace", f"Full checks a card, average, {n}", known_of(runs, len(recent), lambda v: f"{sum(v) / len(v):.1f}"))
    add("Pace", f"Lines changed a card, median, {n}", str(median([p["added"] + p["removed"] for p in recent])))
    waiting = [f"#{c['pr']}" if c["pr"] else f"card #{c['issue']} (pull request not known yet)" for c in d["cards"] if str(c["pr"]) not in prs]
    add("Pace", "Cards not in the GitHub data yet", ", ".join(waiting) or "0")
    return out


def render(d):
    lines = ["# Metrics", "",
             "Generated by `tools/metrics.py write`; do not edit. How they are used: [workflow.md](workflow.md).",
             f"GitHub data as of {d['github']['collected_at']}.", "",
             "Found and fixed: `defect` rows a card's merge added to [findings.md](findings.md), or turned to fixed.",
             "Brought in: the card's `escaped` in `metrics/records.json`, also when a later card found it.",
             "A gap that becomes a defect counts as found; a defect found and fixed in one card counts in both.",
             "Full checks: runs of `card.py check`, those that stopped at a cheap step or were stopped included; a run "
             "passed if it stamped its commit."]
    group = None
    for g, name, value, target, met in figures(d):
        if g != group:
            lines += ["", f"## {g}", "", "| Figure | Now | Target | Met |", "|---|---|---|---|"]
            group = g
        lines.append(f"| {name} | {value} | {target} | {'' if met is None else 'yes' if met else '**no**'} |")
    lines += ["", "## Cards", "", "| Card | Pull request | Lines changed | Review rounds | First commit to merge | Open to merge | Open defects after it "
              "| Defects found | Defects fixed | Brought in | Full checks |",
              "|---|---|---|---|---|---|---|---|---|---|---|"]
    for c in d["cards"]:
        p = d["github"]["pull_requests"].get(str(c["pr"]))
        times = [f"{round(minutes(p[k], p['merged']))} min" for k in ("first_commit", "opened")] if p else ["", ""]
        size, left = (p["added"] + p["removed"], p["open_defects"]) if p else ("", "")
        found, fixed = ["" if not p else "not known" if p.get(k) is None else len(p[k]) for k in ("found", "fixed")]
        ran = p and p.get("full_checks")
        busy = f", {ran['not_ready']} on a machine that was not ready" if ran and ran.get("not_ready") else ""
        ran = f"{ran['run']}, {ran['passed']} passed{busy}" if ran else "not known"
        number = f"#{c['pr']}" if c["pr"] else "not known yet"
        lines.append(f"| #{c['issue']} | {number} | {size} | {rounds(c, d['github']) or 'not known'} | {times[0]} | {times[1]} | {left} "
                     f"| {found} | {fixed} | {len(c.get('escaped', []))} | {ran} |")
    return "\n".join(lines) + "\n"


def gh(*args):
    try:
        r = subprocess.run(["gh", *args], capture_output=True, text=True, cwd=ROOT, timeout=GH_TIMEOUT)
    except subprocess.TimeoutExpired:
        raise RuntimeError(f"gh {' '.join(args[:3])}: no answer in {GH_TIMEOUT} s")
    if r.returncode:
        raise RuntimeError(f"gh {' '.join(args[:3])}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def first_attempt(run, jobs):
    """How the first attempt of a run ended and how long it took. A later attempt must not hide a failure, and
    the run's own `updated_at` moves long after it ended, so both come from the jobs."""
    jobs = [j for j in jobs if j["run_attempt"] == 1 and j["completed_at"]]
    ends = {j["conclusion"] for j in jobs}
    conclusion = "failure" if ends & {"failure", "timed_out", "startup_failure"} else "cancelled" if "cancelled" in ends else "success"
    ran = [j["completed_at"] for j in jobs if j["conclusion"] != "skipped"]
    return {"workflow": run["name"], "commit": run["head_sha"][:12], "conclusion": conclusion if jobs else "failure" if run["conclusion"] == "startup_failure" else run["conclusion"],
            "seconds": round(minutes(run["created_at"], max(ran)) * 60) if ran else 0}


API = "repos/{owner}/{repo}"


def log_at(commit):
    return base64.b64decode(gh("api", f"{API}/contents/{FINDINGS}?ref={commit}")["content"]).decode("utf-8")


def saved_at(commit):
    """The wrong answers and the steps of the plan after a merge, or None before they were recorded."""
    def file(name):
        try:
            return json.loads(base64.b64decode(gh("api", f"{API}/contents/{name}?ref={commit}")["content"]))
        except RuntimeError as e:
            if "HTTP 404" not in str(e):
                raise
            return None

    model, steps = file(ENGINE_MODEL), file(PLAN)
    return {"engine": model and engine_of(model), "plan": steps and outline(steps)}


def defect_changes(commit):
    """What a merge changed in the findings log, against main as it was before (its first parent)."""
    try:
        before = log_at(gh("api", f"{API}/commits/{commit}")["parents"][0]["sha"])
    except RuntimeError as e:
        if "HTTP 404" not in str(e):
            raise
        before = None
    return changes(before, None if before is None else log_at(commit))


def gates_of(jobs):
    """How the step of the gates ended, in the jobs of one run as GitHub's jobs API gives them; None when no job has it."""
    return next((s["conclusion"] for j in jobs for s in j.get("steps", []) if s["name"] == GATES_STEP), None)


def git(*args):
    try:
        r = subprocess.run(["git", *args], capture_output=True, text=True, cwd=ROOT, timeout=GH_TIMEOUT)
    except subprocess.TimeoutExpired:
        raise RuntimeError(f"git {' '.join(args[:1])}: no answer in {GH_TIMEOUT} s")
    if r.returncode:
        raise RuntimeError(f"git {args[0]}: {r.stderr.strip()}")
    return r.stdout


def built_of(text):
    """The numbers of the gates that `GATES` calls built, in the text of tools/stage1_gates.py. Nothing of it is run."""
    for node in ast.parse(text).body:
        targets = node.targets if isinstance(node, ast.Assign) else [node.target] if isinstance(node, ast.AnnAssign) and node.value else []
        if any(getattr(t, "id", None) == "GATES" for t in targets):
            return [number for number, _, built in ast.literal_eval(node.value) if built]
    return []


def built_at(commit):
    """The gates that were built at a commit; none when the file was not there."""
    try:
        listed = git("ls-tree", commit, "--", GATES_FILE)
    except RuntimeError as e:
        raise RuntimeError(f"{e}; is the commit here? run `git fetch origin main`")
    if not listed:
        return []
    try:
        return built_of(git("show", f"{commit}:{GATES_FILE}"))
    except SyntaxError as e:
        raise RuntimeError(f"{GATES_FILE} at {commit[:12]} cannot be read: {e}")


def latest_run(runs):
    """The latest run that says something, of finished runs, newest first. A push cancels the run before it, and a run
    that could not start has no jobs."""
    run = next((r for r in runs if r["conclusion"] not in ("cancelled", "startup_failure")), None)
    if run is None:
        raise RuntimeError(f"the latest {len(runs)} finished runs on main were all cancelled or could not start")
    return run


def closed_by(issue, taken):
    """The merged pull request of this repository that closed the issue, or None, as for an open issue. Of those that name
    the issue it is the last one merged by the time it was closed. `taken`: those that records of the issue name."""
    said = gh("issue", "view", str(issue), "--json", "closedByPullRequestsReferences,url,closedAt")
    if not said["closedAt"]:
        return None
    here = said["url"].rsplit("/issues/", 1)[0] + "/pull/"   # a pull request of another repository may close it too
    merged = [(gh("pr", "view", str(p["number"]), "--json", "mergedAt")["mergedAt"], p["number"])
              for p in said["closedByPullRequestsReferences"] if p["url"].startswith(here) and p["number"] not in taken]
    return max(((at, number) for at, number in merged if at and at <= said["closedAt"]), default=(None, None))[1]


def with_numbers(text, found):
    """The text of records.json with the numbers of `found`, {issue: pull request}, in place of null; the rest as it was."""
    for issue, number in found.items():
        text, n = re.subn(rf'("issue":\s*{issue},\s*"pr":\s*)null\b', rf"\g<1>{number}", text, count=1)
        if not n:
            raise RuntimeError(f'{RECORDS}: no `"issue": {issue}, "pr": null` to write #{number} into; type it there')
    return text


def collect(cards, known):
    """-> the new github.json. A card of `cards` without a number gets it, when a merged pull request closed its issue.
    `main` writes records.json before github.json: after a write that failed between them, collect again."""
    api = API
    for c in cards:
        if c["pr"] is None:
            c["pr"] = closed_by(c["issue"], {o["pr"] for o in cards if o["issue"] == c["issue"]})

    def defects_at(commit):
        return len(open_defects(findings(log_at(commit))))

    def merge_of(n):
        return gh("pr", "view", n, "--json", "mergeCommit")["mergeCommit"]["oid"]

    def one(n):
        try:
            p = gh("pr", "view", str(n), "--json", "createdAt,mergedAt,additions,deletions,commits,headRefName,body,mergeCommit")
        except RuntimeError as e:
            if "Could not resolve to a PullRequest" in str(e):   # the card's own, before it is opened
                return None
            raise
        if not p["mergedAt"]:
            return None
        runs = gh("api", f"{api}/actions/runs?branch={p['headRefName']}&event=pull_request&per_page=100")["workflow_runs"]
        if any(r["status"] != "completed" for r in runs):   # kept for ever once saved, so not yet
            return None
        return {
            "opened": p["createdAt"], "merged": p["mergedAt"], "added": p["additions"], "removed": p["deletions"],
            "first_commit": min(c["authoredDate"] for c in p["commits"]),
            "open_defects": defects_at(p["mergeCommit"]["oid"]), **defect_changes(p["mergeCommit"]["oid"]),
            **saved_at(p["mergeCommit"]["oid"]),
            "full_checks": full_checks(p["body"]),
            "review_rounds": int(said[1]) if (said := re.search(r"(?m)^Review-rounds: ([1-9]\d*)\s*$", p["body"])) else None,
            "runs": sorted((first_attempt(r, gh("api", f"{api}/actions/runs/{r['id']}/jobs?filter=all&per_page=100")["jobs"])
                            for r in runs), key=lambda r: (r["workflow"], r["commit"], r["conclusion"], r["seconds"]))}

    numbers = sorted({c["pr"] for c in cards if c["pr"]} - {int(n) for n in known})
    for n, p in known.items():
        if "open_defects" not in p:   # saved before this figure existed
            p["open_defects"] = defects_at(merge_of(n))
        if "found" not in p:
            p.update(defect_changes(merge_of(n)))
        if "engine" not in p:
            p.update(saved_at(merge_of(n)))
    with ThreadPoolExecutor(6) as pool:
        prs = known | {str(n): p for n, p in zip(numbers, pool.map(one, numbers)) if p}
    prs = {n: prs[n] for n in sorted(prs, key=int)}
    required = set()
    for rules in gh("api", f"{api}/rulesets"):
        for rule in gh("api", f"{api}/rulesets/{rules['id']}")["rules"] if rules["enforcement"] == "active" else []:
            if rule["type"] == "required_status_checks":
                required |= {c["context"] for c in rule["parameters"]["required_status_checks"]}
    run = latest_run(gh("api", f"{api}/actions/workflows/ci.yml/runs?branch=main&event=push&status=completed&per_page=30")["workflow_runs"])
    jobs = gh("api", f"{api}/actions/runs/{run['id']}/jobs?per_page=100")["jobs"]
    return {"collected_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%MZ"), "pull_requests": prs,
            "required_checks": sorted(required),
            "main_ci": {"commit": run["head_sha"][:12], "gates": gates_of(jobs), "built": built_at(run["head_sha"]),
                        "jobs": {j["name"]: j["conclusion"] for j in sorted(jobs, key=lambda j: j["name"])}}}


def main(argv):
    if len(argv) != 1 or argv[0] not in ("plan", "report", "write", "check", "collect"):
        print(__doc__, file=sys.stderr)
        return 2
    try:
        if argv[0] == "collect":
            old = json.loads((ROOT / GITHUB).read_text(encoding="utf-8")) if (ROOT / GITHUB).is_file() else {}
            text = (ROOT / RECORDS).read_text(encoding="utf-8")
            cards = json.loads(text)["cards"]
            unnumbered = [c for c in cards if c["pr"] is None]
            data = collect(cards, old.get("pull_requests", {}))
            text = with_numbers(text, {c["issue"]: c["pr"] for c in unnumbered if c["pr"]})
            (ROOT / RECORDS).write_text(text, encoding="utf-8")
            (ROOT / GITHUB).write_text(json.dumps(data, indent=1) + "\n", encoding="utf-8")
        d = load()
        bad = problems(d)
        pages = {PAGE: render(d), PLAN_PAGE: render_plan(d)}
    except (OSError, ValueError, KeyError, IndexError, RuntimeError) as e:
        print(f"metrics: {type(e).__name__}: {e}", file=sys.stderr)
        return 2
    if argv[0] == "plan":
        print(pages[PLAN_PAGE], end="")
    elif argv[0] == "report":
        for g, name, value, target, met in figures(d):
            print(f"{'MISS' if met is False else 'ok' if met else '':4}  {name}: {value}" + (f"  (target {target})" if target else ""))
    elif argv[0] in ("write", "collect"):
        for name, page in pages.items():
            (ROOT / name).write_text(page, encoding="utf-8")
    else:
        bad += [f"{name} is out of date: run tools/metrics.py write" for name, page in pages.items()
                if not (ROOT / name).is_file() or (ROOT / name).read_text(encoding="utf-8") != page]
    for b in bad:
        print(f"metrics: {b}", file=sys.stderr)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
