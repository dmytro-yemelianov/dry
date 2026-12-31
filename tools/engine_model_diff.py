#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Does the engine say of a program what Klipper, Marlin and RepRapFirmware do with it?

    tools/engine_model_diff.py RUNNER DRY             compares everything
    tools/engine_model_diff.py RUNNER DRY NAME        one program of cases.py, printed
    tools/engine_model_diff.py RUNNER DRY --table     everything, and every cell of the table with its state
    tools/engine_model_diff.py RUNNER DRY --write     the same, and writes the figures into docs/metrics/engine_model.json

RUNNER is target/release/examples/run_programs (`cargo build --release -p dry-core --example run_programs`), which imports and rewrites
all programs in one process; DRY is the dry binary, and what it says of every SAMPLE-th program must be the same, with a
profile too for some of them and for programs of which the profile changes the answer.

The programs of conformance/machine-model/cases.py go through import (tools/import_model_diff.py), with and without a
profile that names the firmware, and through verify with a limit for every rule (tools/verify_model_diff.py), and those of
KINDS through rewrite in every mode (tools/rewrite_model_diff.py), with a
profile where that changes the rewrite. Each says what is compared.

The one machine state, which no part of the engine uses yet, is compared with the model after every line, also of the
programs of odd() (tools/state_model_diff.py). It has no findings: every difference is a fault. Its figures stand under
`state` and are no part of the wrong answers.

Every difference must belong to an open finding: the files have for each a reading, a change of the model that makes
it what the engine takes it for, and there must be no difference to the model with the readings of some findings. The number
of differences of each is in docs/metrics/engine_model.json. Another number is a fault: more may be a new defect under
an old name, fewer a finding that is gone.

A cell of the table is what a command does to one field on one firmware, or that it does nothing, or that the firmware
does not have it. It counts as checked if an answer of the comparison comes out otherwise once the cell is broken: the
field keeps its value, or a command without effect becomes an unknown one. Less to compare is not enough. This is computed for every cell, not sampled, on the programs
`alone`, `print` and `neutral` with its command. A checked cell violates a finding if breaking it changes a difference,
or what the model has there; else it is unknown if it changes what import does not know or reports; else it agrees. A
rule counts as checked if every other value that another firmware has for it is noticed, on RULE_PROGRAMS.

For verify a cell is a rule on a firmware. It counts as checked if some move breaks the limit and some keeps it, Dry
says so of both, and Dry leaves it open for some, if the rule can; it violates if Dry says otherwise of any line, and else is unknown if Dry leaves any open.

Each run also compares wrong answers on purpose (CONTROLS of the files) and fails if one is not noticed.
Exit: 0 every difference is known, 1 a difference, another figure or a control not seen, 2 a fault of the setup.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from functools import lru_cache, partial
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "conformance/machine-model"), str(ROOT / "tools")]
import import_model_diff as imports  # noqa: E402
import rewrite_model_diff as rewrites  # noqa: E402
import state_model_diff as machine_state  # noqa: E402
import verify_model_diff as reviews  # noqa: E402
from cases import cases, lines as lines_of, neutral, odd  # noqa: E402
from interpreter import known, load  # noqa: E402
from model_machine import Remembered  # noqa: E402

FIRMWARES = ("klipper", "marlin", "rrf")
FLAVORS = ("", "klipper", "marlin", "duet")  # in a profile, and in the order of the runner's answers
FIGURES = ROOT / "docs/metrics/engine_model.json"
SAMPLE = 250
SHOWN = int(os.environ.get("SHOWN", 20))  # differences printed
RULE_PROGRAMS = re.compile(r"alone: (stated|relative, absolute E|factors|tool 1): |print: absolute E, withdrawn: |"
                           r"print: relative E to withdraw: [GM][89]|beside: M82: M118|joined: G1 .* [|] M83")


class Engine:
    """What the engine makes of a program, from one process that answers line by line."""

    def __init__(self, runner):
        self.process = subprocess.Popen([runner], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.process.stdin.write(json.dumps(reviews.LIMITS) + "\n")
        self.seconds = 0  # that it took to answer
        self.left = []  # what a line may leave behind, by the number that the runner gives it

    def __call__(self, lines, rewrite, review=False, state=False):
        began = time.perf_counter()
        self.process.stdin.write(json.dumps([rewrite, review, state, "\n".join(lines) + "\n"]) + "\n")
        self.process.stdin.flush()
        answer = self.process.stdout.readline()
        self.seconds += time.perf_counter() - began
        answer = json.loads(answer)
        if state:
            self.left += map(machine_state.decoded, answer["states"]["new"])
        return answer


def start(runner):
    global engine
    engine = Engine(runner)


def timed(work, job):
    """The result of the work, the seconds it took, and how many of them the engine took."""
    began, waited = time.perf_counter(), engine.seconds
    result = work(job)
    return result, time.perf_counter() - began, engine.seconds - waited


def judge_states(job):
    """({(firmware, field): lines that differ}, [text]) of the machine state in one program."""
    lines = engine(job[1], False, state=True)["states"]["lines"]
    return machine_state.judge(job[1], lines, engine.left)


def judge(job):
    """({what was compared: number}, [(part, firmware, what, findings or None)]) of one program."""
    name, program = job
    counts, found = Counter(), []
    has_rewrite = name.startswith(rewrites.KINDS)
    text = rewrites.marked(program) if has_rewrite else program
    answer = engine(text, has_rewrite, True)
    unnamed, *named = answer["imports"]
    if "error" in unnamed:
        counts["import: files refused"] += 1
    else:
        for imported in filter(None, (unnamed, *named)):
            for line, field, claim, truth in imports.result(text, imported):
                found.append(("import result", "any", f"line {line}: {field} is {claim}, not {truth}", None))
            counts["import: lines reported"] += len(imported["unmodeled_commands"])
            for line, what, why in imports.unreported(text, imported):
                found.append(("import reports", "any", f"line {line} is not applied and not reported: {what}", why or None))
        of_import = {}
        for firmware, own in zip(FIRMWARES, named):
            for how, imported in (("", own or unnamed), (" without a name", own and unnamed)):
                if not imported:
                    continue  # the same as with the name
                claims = [*imports.compare(program, imported, imports.machine_for(firmware))]
                counts.update(f"import: values {claim[2]}" for claim in claims)
                wrong = imports.wrong(claims)
                if wrong:
                    line, field, _, claim, value = wrong
                    of_import[firmware, how] = imports.findings(program, imported, firmware)
                    found.append((f"import{how}", firmware, f"line {line}: {field} is {claim}, the model has {value}",
                                  of_import[firmware, how]))
        for number, firmware in enumerate(FIRMWARES, 1):
            of, limits = answer["imports"], answer["reviews"]
            for how in ("", " without a name")[:1 + bool(limits[number])]:
                imported, review = (of[0], limits[0]) if how else (of[number] or of[0], limits[number] or limits[0])
                found += [(f"verify severity{how}", firmware, what, None) for what in reviews.other_severities(review)]
                states = reviews.compare(program, imports.machine_for(firmware), imported, review)
                if not how:
                    counts.update((rule, firmware, state) for _, rule, state in states)
                for state, line, rule, why in reviews.explained(program, imported, review, firmware, states,
                                                                of_import.get((firmware, how)) or ()):
                    found.append((f"verify {state}{how}", firmware, f"line {line}: {rule}", why))
    if has_rewrite:
        unnamed, *named = answer["rewrites"]
        counts["rewrite: rewrites compared" if unnamed else "rewrite: rewrites refused"] += 2 * len(rewrites.MODES)
        # With a profile that names a firmware only what differs from the one without, and on that firmware.
        for how, texts, on in (("", unnamed, FIRMWARES), *((" with a profile", own, (f,)) for own, f in zip(named, FIRMWARES))):
            if how and texts:
                counts["rewrite: rewrites compared that a profile changes"] += 2 * len(rewrites.MODES)
            for aspect, mode, absolute_e, firmware, what, why in rewrites.judge(program, texts or {}, on):
                found.append((f"rewrite {aspect}{how}", firmware, f"{mode}{', absolute E' * absolute_e}: {what}", why))
    return counts, found


# The cells.

def fields_of(cell, groups):
    """The fields that the statements of a cell may touch, and `moves`."""
    found = set()
    for statement in [*cell["do"], *cell.get("may", [])]:
        action = re.sub(r"^when .*?: ", "", statement)
        word, _, rest = action.partition(" ")
        if word in ("move", "arc"):
            found |= {"x", "y", "z", "e", "retracted", "moves"}
        elif action == "home":
            found |= {"x", "y", "z", "ox", "oy", "oz"}
        elif action == "firmware retraction":
            found |= {"retracted", "moves"}
        elif word in ("place", "shift"):
            found |= {rest[0], "o" + rest[0]} | ({"h" + rest[0]} if word == "shift" else set())
        elif action not in ("ignore", "stop"):
            names = rest if word in ("forget", "lose") else action if " = " not in action else re.split(r"[ \[]", action)[0]
            found |= {f for name in names.split(":")[0].split() for f in groups.get(name, [name])}
    return sorted(found)


def cells(row, firmware, groups):
    if row[firmware] == "unknown":
        return ["not there"]
    return fields_of(row[firmware], groups) or ["nothing"]


def broken(machine, name, field):
    """The machine with one cell of the table broken."""
    obey, row = machine.obey, machine.rows[name]

    def obey_otherwise(this):
        if this is not row:
            return obey(this)
        if field == "nothing":
            return obey(machine.rows["unknown command"])
        if field == "not there":
            return None
        before, moves = machine.state, len(machine.moves)
        try:
            obey(this)
        finally:
            if field == "moves":
                del machine.moves[moves:], machine.beside[moves:]
            else:
                machine.set(field, before[field])
                machine.lost = [[" ".join(f for f in machine.names(names) if f != field), reason]
                                for names, reason in machine.lost]
        return None

    machine.obey = obey_otherwise
    return machine


def outcome(part, program, answer, firmware, machine, plain):
    """What the comparison says, line by line or rewrite by rewrite; None if there is nothing to compare, or if the source
    does the same on `plain`, the machine without the change."""
    if part == "import":
        named = answer["imports"][1 + FIRMWARES.index(firmware)] or answer["imports"][0]
        if "error" in named or plain and same_steps(program, machine, plain):
            return None
        claims = imports.compare(program, named, machine)
        return [(*claim[:3], claim[4] if claim[2] == "wrong" and known(claim[4]) else None) for claim in claims]
    marked = rewrites.marked(program)
    if plain and same_steps(program, machine, plain):
        return None
    source = rewrites.run(marked, firmware, machine=machine)
    out, seen = [], set()
    for mode, texts in (answer["rewrites"][0] or {}).items():
        for text in texts:
            if (text, mode == "max") not in seen:
                seen.add((text, mode == "max"))
                after = rewrites.run(text.splitlines(), firmware, machine=machine)
                for name, compare in rewrites.ASPECTS.items():
                    what = compare(source, after, mode)
                    out.append((mode, name, "wrong" if what else "right", what))
    return out


def same_steps(program, machine, plain):
    return all(a.line == b.line and a.beside == b.beside for a, b in zip(machine.run(program), plain.run(program)))


def state_of(before, after):
    """How a cell or rule stands in one program: None if breaking it changes no answer. A value that only one side has is
    no answer, for there is only less or more to compare; whether there is a move and whether the print ends is one."""
    def by_place(claims):
        seen = Counter()
        for claim in claims:
            seen[claim[:2]] += 1
            yield (*claim[:2], seen[claim[:2]]), claim[2:]

    before, after = dict(by_place(before)), dict(by_place(after))
    changed = {before[place][0] for place in before.keys() & after.keys() if before[place] != after[place]}
    changed |= {before[place][0] for place in before.keys() - after.keys() if place[1] in ("the end", "motion")} - {"right"}
    changed |= {"right" for place in after.keys() - before.keys() if place[1] in ("the end", "motion") and after[place][0] == "wrong"}
    if not changed:
        return None
    return "violates" if "wrong" in changed else "unknown" if changed & {"unknown", "reported"} else "agrees"


WORST = ("violates", "unknown", "agrees", "not checked")


@lru_cache(4096)
def answered(program, rewrite):
    """The answer of the engine. The rules all ask for the same programs."""
    return engine(rewrites.marked(program) if rewrite else program, rewrite)


def judge_cells(job):
    """[(part, name of the cell, firmware, field, state)] of one row, neutral command or rule, on the programs of it."""
    kind, name, programs = job
    table, rows = load()
    answers = [(program, answered(tuple(program), rewrite), rewrite) for rewrite, program in programs]
    changes = []  # (firmware, field, function that breaks the machine)
    for firmware in FIRMWARES:
        if kind == "row":
            changes += [(firmware, field, [lambda m, field=field: broken(m, name, field)])
                        for field in cells(rows[name], firmware, table["groups"])]
        elif kind == "neutral":
            def swap(machine):
                machine.neutral = machine.neutral ^ {name}
                return machine
            changes.append((firmware, "nothing" if table["neutral"][name][firmware] != "unknown" else "not there", [swap]))
        else:
            rule = next(rule for rule in table["rule"] if rule["id"] == name)
            others = [rule[f]["is"] for f in FIRMWARES]
            others = [o for n, o in enumerate(others) if o != rule[firmware]["is"] and o not in others[:n]]

            def give(machine, other):
                machine.rule = {**machine.rule, name: other}
                return machine
            changes.append((firmware, "rule", [lambda m, other=other: give(m, other) for other in others]))
    out, plain = [], {}
    for part, module, new in (("import", imports, imports.Import), ("rewrite", rewrites, rewrites.Machine)):
        for firmware, field, breaks in changes:
            states, sound = [], module.machine_for(firmware)
            for change in breaks:
                state, machine = WORST[-1], Remembered(change(new(firmware)))
                for n, (program, answer, rewrite) in enumerate(answers):
                    if part == "rewrite" and not rewrite:
                        continue
                    after = outcome(part, program, answer, firmware, machine, sound)
                    if after is not None:
                        key = part, firmware, n
                        if key not in plain:
                            plain[key] = outcome(part, program, answer, firmware, sound, None)
                        now = state_of(plain[key], after)
                        state = min(state, now or state, key=WORST.index)
                    if state == WORST[0] or kind == "rule" and state != WORST[-1]:
                        break
                states.append(state)
            state = WORST[-1] if WORST[-1] in states or not states else min(states, key=WORST.index)
            out.append((part, kind, name, firmware, field, state))
    return out


def cell_jobs(programs):
    """(kind, name, [(whether it is rewritten, program)]) for every row, neutral command and rule."""
    table, _ = load()
    by_line = {}
    for name, program in programs:
        kind, *rest = name.split(": ", 2)
        if kind in ("alone", "print"):
            by_line.setdefault(rest[1], []).append((kind == "print", program))
        elif kind == "neutral":
            by_line.setdefault(rest[0].split()[0], []).append((True, program))
    for row in table["row"]:
        lines = lines_of({"row": [row]}, "examples") + lines_of({"row": [row]}, "forms")
        yield "row", row["commands"][0], [program for line in lines for program in by_line[line]]
    for name in neutral(table):
        yield "neutral", name, by_line[name]
    for rule in table["rule"]:
        yield "rule", rule["id"], [(name.startswith(rewrites.KINDS), program) for name, program in programs
                                   if RULE_PROGRAMS.match(name)]


# The runner against the CLI.

def told_by_the_profile(ask, programs):
    """For each firmware a program of which import says something else once a profile names the firmware."""
    chosen = {}
    for name, program in programs:
        if name.startswith("print: relative E: "):
            for flavor, imported in zip(FLAVORS[1:], ask(program, True)["imports"][1:]):
                if imported:
                    chosen.setdefault(flavor, (name, program))
    return chosen


def in_the_report(review):
    """A review as a report has it, {rule: lines} and the first line that each rule did not check."""
    return review["findings"], {rule: min(lines) for rule, lines in review["unchecked"].items()}, review["severities"]


def differs_from_cli(dry, ask, programs, profile=True, flavors=("", "klipper", "marlin", "duet"), limits=reviews.LIMITS):
    """The first program of which the CLI says something else than the runner, or None. `profile`: whether it is given
    the one that names the firmware; `limits`: those it is given."""
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder) / "program.gcode"

        def cli(command, flavor, *args):
            named = ["--profile", f"{folder}/{flavor}"] if flavor and profile else []
            return subprocess.run([dry, command, str(file), *named, *args], capture_output=True, text=True)

        for flavor in FLAVORS:
            named = {"firmware": {"flavor": flavor}} if flavor and profile else {}
            (Path(folder) / f"{flavor} limits").write_text(json.dumps({**limits, **named}))
            if flavor:
                (Path(folder) / flavor).write_text(json.dumps(named))
        for name, program in programs:
            file.write_text("\n".join(program) + "\n")
            answer = ask(program, name.startswith(rewrites.KINDS), True)
            for flavor in flavors:
                n = FLAVORS.index(flavor)
                said, rewritten = (answer[part][n] or answer[part][0] for part in ("imports", "rewrites"))
                done = cli("import-gcode", flavor)
                if "error" in said:
                    if not done.returncode or said["error"] not in done.stderr:
                        return f"{name}: import-gcode {flavor}"
                    continue
                report = json.loads(cli("review-gcode", flavor, "--json").stdout)
                reported = [f["source_line"] for f in report["findings"] if f["rule"] == "unmodeled-gcode"]
                if json.loads(done.stdout) != said["toolpath"] or reported != [u["source_line"] for u in said["unmodeled_commands"]]:
                    return f"{name}: import-gcode or review-gcode {flavor}"
                limited = subprocess.run([dry, "review-gcode", str(file), "--json", "--profile", f"{folder}/{flavor} limits"],
                                         capture_output=True, text=True)
                listed = json.loads(limited.stdout)["findings"]
                review = {"findings": {}, "unchecked": {}, "severities": sorted(
                    [rule, severity.lower()] for rule, severity in {(f["rule"], f["severity"]) for f in listed} if rule != "unmodeled-gcode")}
                if limited.returncode != any(f["severity"].lower() == "error" for f in listed):
                    return f"{name}: review-gcode {flavor} with limits exits with {limited.returncode}"
                for f in listed:
                    unchecked = f["rule"] == "not-checked"
                    if f["rule"] != "unmodeled-gcode":
                        lines = review["unchecked" if unchecked else "findings"].setdefault(
                            f["message"].split()[0] if unchecked else f["rule"], [])
                        lines += {f["source_line"]} - {*lines}
                if in_the_report(review) != in_the_report(answer["reviews"][n] or answer["reviews"][0]):
                    return f"{name}: review-gcode {flavor} with limits"
                for mode, texts in (rewritten or {}).items():
                    for text, absolute in zip(texts, ([], ["--absolute-e"])):
                        if cli("rewrite-gcode", flavor, *rewrites.MODES[mode], *absolute).stdout != text:
                            return f"{name}: rewrite-gcode {flavor} {mode} {absolute}"
    return None


def all_cli_faults(dry, programs):
    ask, faults = engine, []
    chosen = told_by_the_profile(ask, programs)
    wrong = differs_from_cli(dry, ask, programs[::SAMPLE], flavors=("",)) or differs_from_cli(
        dry, ask, [*programs[::SAMPLE * 10], *chosen.values()])
    if wrong:
        faults.append(f"THE RUNNER IS NOT THE CLI: {wrong}")
    for flavor, program in chosen.items():
        if not differs_from_cli(dry, ask, [program], profile=False, flavors=(flavor,)):
            faults.append(f"NOT NOTICED: a CLI that ignores a {flavor} profile, in {program[0]}")
    if chosen and not differs_from_cli(dry, ask, [[*chosen.values()][0]], flavors=("",), limits={}):
        faults.append("NOT NOTICED: a CLI that ignores the limits of a profile")
    if {*chosen} != {*FLAVORS[1:]}:
        faults.append(f"no program for the profile of every firmware: {[*chosen]}")
    return faults


def unexplained_or_stale(listed):
    for one, number in listed.items():
        if "NEW" in one:
            yield f"NO FINDING EXPLAINS {number} of {one.replace(': NEW', ' on')}"
    for part, known in (("import", imports.KNOWN), ("rewrite", rewrites.KNOWN)):
        for finding, on in known.items():
            for firmware in on:
                if not any(one.startswith(part) and one.endswith(f": {finding} {firmware}") for one in listed):
                    yield f"{part}: {finding} explains nothing on {firmware}, so its entry in KNOWN must go"
    for finding in reviews.KNOWN:
        if not any(one.startswith("verify") and one.split()[-2] == finding for one in listed):
            yield f"verify: {finding} explains nothing, so its entry in KNOWN must go"
    for part, lines in (("import reports", imports.SILENT), ("rewrite lines", rewrites.LOST)):
        yield from (f"{part}: {finding} explains nothing, so its entry must go" for finding in lines
                    if f"{part}: {finding} any" not in listed)


def show(name, program):
    counts, found = judge((name, program))
    for part, firmware, what, why in found:
        print(f"{' and '.join(why) if why else 'DIFFERENT'}: {part}: {firmware}: {what}")
    print("\n".join(rewrites.marked(program)))
    answers = engine(rewrites.marked(program), True)["rewrites"] if name.startswith(rewrites.KINDS) else ()
    for flavor, answer in zip(FLAVORS, answers):
        for mode, texts in (answer or {}).items():
            for text, how in zip(texts, ("", ", absolute E")):
                print(f"--- {mode}{how}{flavor and ', profile ' + flavor}\n{text}")
    return int(any(not one[3] for one in found))


def main(argv):
    options = {a for a in argv if a in ("--table", "--write")}
    runner, dry, *wanted = [a for a in argv if a not in options] if len(argv) > 1 else ("", "")
    if not runner or len(wanted) > 1:
        print(__doc__, file=sys.stderr)
        return 2
    programs = [(name, program) for name, program in cases() if not wanted or name in wanted]
    if not programs:
        print("no such program", file=sys.stderr)
        return 2
    if wanted:
        start(runner)
        return show(*programs[0])
    faults, counts, listed, shown, seconds, began = [], Counter(), Counter(), 0, [], time.perf_counter()
    wrong_answers = Counter()  # each once, also if several findings make it wrong
    of_states, stated = Counter(), [*programs, *odd()]
    with ProcessPoolExecutor(min(4, os.cpu_count() or 1), initializer=start, initargs=(runner,)) as pool:
        cli = pool.submit(timed, partial(all_cli_faults, dry), programs)
        judged_cells = pool.map(partial(timed, judge_cells), cell_jobs(programs))
        for (name, _), ((number, found), *took) in zip(programs, pool.map(partial(timed, judge), programs, chunksize=256)):
            seconds.append(("programs", *took))
            counts.update(number)
            for part, firmware, what, why in found:
                wrong_answers[part.split()[0]] += 1
                listed.update(f"{part}: {finding} {firmware}" for finding in why or ["NEW"])
                if not why and shown < SHOWN:
                    shown += 1
                    print(f"DIFFERENT: {name}: {part}: {firmware}: {what}")
        for (name, _), ((number, found), *took) in zip(stated, pool.map(partial(timed, judge_states), stated, chunksize=256)):
            seconds.append(("states", *took))
            of_states.update(number)
            for firmware, what in found:
                if shown < SHOWN:
                    shown += 1
                    print(f"DIFFERENT: {name}: the state: {firmware}: {what}")
        judged = []
        for some, *took in judged_cells:
            seconds.append(("cells", *took))
            judged += some
        wrong, *took = cli.result()
        seconds.append(("CLI", *took))
        faults += wrong
    verified = Counter({what: number for what, number in counts.items() if isinstance(what, tuple)})
    judged += [("verify", "cell", rule, firmware, "limit", state) for rule, firmware, state in reviews.cells(verified)]
    counts = Counter({what: number for what, number in counts.items() if what not in verified})
    limits = Counter()
    for (_, _, state), number in verified.items():
        limits["broken" if state.startswith("broken") else state] += number
    limits = dict(sorted(limits.items()))
    figures = {"programs": len(programs), "compared": dict(sorted(counts.items())), "limits": limits, "wrong": dict(sorted(wrong_answers.items())),
               "known": dict(sorted(listed.items())), "state": machine_state.figures(of_states, stated), "cells": {}}
    for part in ("import", "rewrite"):
        for kind, name in (("cell", "cells"), ("rule", "rules")):
            tally = Counter(cell[5] for cell in judged if cell[0] == part and (cell[1] == "rule") == (kind == "rule"))
            figures["cells"][f"{part} {name}"] = {state: tally[state] for state in WORST}
    figures["cells"]["verify limits"] = {state: sum(cell[0] == "verify" and cell[5] == state for cell in judged) for state in WORST}
    if "--table" in options:
        for (rule, firmware, state), number in sorted(verified.items()):
            print(f"verify: {rule}: {firmware}: {number} lines {state}")
        for part, kind, name, firmware, field, state in judged:
            print(f"{part}: {kind} {name}: {firmware}: {field}: {state}")
    print(json.dumps(figures, indent=1))

    faults += unexplained_or_stale(listed)
    faults += [f"no program keeps {cell[2]} on {cell[3]}, breaks each end of it and leaves it open, seen by Dry" for cell in judged
               if cell[0] == "verify" and cell[5] == "not checked"]
    base = Engine(runner)(imports.BASE, False)["imports"][0]
    if "error" in base:
        faults.append(f"IMPORT REFUSES the program of its controls: {base['error']}")
    missed = [*(imports.CONTROLS if "error" in base else imports.missed_controls(base)), *rewrites.missed_controls(),
              *reviews.missed_controls()]
    missed_states, tried = machine_state.missed_controls()
    missed += missed_states
    faults += [f"THE MACHINE STATE IS NOT THE MODEL'S on {number} lines: {what}" for what, number in figures["state"]["by field"].items()]
    faults += [f"NOT NOTICED: {what}" for what in missed]
    number = len(imports.CONTROLS) + len(rewrites.CONTROLS) + 3 * len(rewrites.COPIED) + reviews.CONTROL_NUMBER + tried
    print(f"{number - len(missed)} of {number} wrong answers were noticed; {tried} of them are for the machine state, "
          f"{number - tried} for import, rewrite and verify")
    for phase in ("programs", "states", "cells", "CLI"):
        total, waited = (sum(one[n] for one in seconds if one[0] == phase) for n in (1, 2))
        print(f"{phase}: {total:.0f} s over all processes, {waited:.0f} of them in the runner")
    print(f"{time.perf_counter() - began:.0f} s in all")
    if "--write" in options and not faults:
        FIGURES.write_text(json.dumps(figures, indent=1) + "\n")
    elif not FIGURES.is_file() or json.loads(FIGURES.read_text()) != figures:
        faults.append(f"OTHER FIGURES than in {FIGURES.relative_to(ROOT)}: look at each new difference, then --write")
    print("\n".join(faults))
    return int(bool(faults))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
