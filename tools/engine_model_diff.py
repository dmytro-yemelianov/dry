#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Does the engine say of a program what Klipper, Marlin and RepRapFirmware do with it?

    tools/engine_model_diff.py RUNNER DRY             compares everything
    tools/engine_model_diff.py RUNNER DRY NAME        one program of cases.py, printed
    tools/engine_model_diff.py RUNNER DRY --table     everything, and every cell of the table with its state
    tools/engine_model_diff.py RUNNER DRY --write     the same, and writes the figures into docs/metrics/engine_model.json

RUNNER is target/debug/examples/run_programs (`cargo build -p dry-core --example run_programs`), which imports and rewrites
all programs in one process; DRY is the dry binary, and what it says of every SAMPLE-th program must be the same.

The programs of conformance/machine-model/cases.py go through import (tools/import_model_diff.py), with and without a
profile that names the firmware, and those of KINDS through rewrite in every mode (tools/rewrite_model_diff.py). Both
say what is compared.

Every difference must belong to an open finding: the two files have for each a reading, a change of the model that makes
it what the engine takes it for, and there must be no difference to the model with the readings of some findings. The number
of differences of each is in docs/metrics/engine_model.json. Another number is a fault: more may be a new defect under
an old name, fewer a finding that is gone.

A cell of the table is what a command does to one field on one firmware, or that it does nothing, or that the firmware
does not have it. It counts as checked if the comparison comes out otherwise once the cell is broken: the field keeps its
value, or a command without effect becomes an unknown one. This is computed for every cell, not sampled, on the programs
`alone`, `print` and `neutral` with its command. A checked cell violates a finding if breaking it changes a difference,
or what the model has there; else it is unknown if it changes what import does not know or reports; else it agrees. A
rule counts as checked if every other value that another firmware has for it is noticed, on RULE_PROGRAMS.

Each run also compares wrong answers on purpose (CONTROLS of both files) and fails if one is not noticed.
Exit: 0 every difference is known, 1 a difference, another figure or a control not seen, 2 a fault of the setup.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "conformance/machine-model"), str(ROOT / "tools")]
import import_model_diff as imports  # noqa: E402
import rewrite_model_diff as rewrites  # noqa: E402
from cases import cases, lines as lines_of, neutral  # noqa: E402
from interpreter import known, load  # noqa: E402

FIRMWARES = ("klipper", "marlin", "rrf")
FIGURES = ROOT / "docs/metrics/engine_model.json"
SAMPLE = 250
SHOWN = int(os.environ.get("SHOWN", 20))  # differences printed
RULE_PROGRAMS = re.compile(r"alone: (stated|relative, absolute E|factors|tool 1): |print: absolute E, withdrawn: |"
                           r"print: relative E to withdraw: [GM][89]|beside: M82: M118|joined: G1 .* [|] M83")


class Engine:
    """What the engine makes of a program, from one process that answers line by line."""

    def __init__(self, runner):
        self.process = subprocess.Popen([runner], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def __call__(self, lines, rewrite):
        self.process.stdin.write(json.dumps([rewrite, "\n".join(lines) + "\n"]) + "\n")
        self.process.stdin.flush()
        return json.loads(self.process.stdout.readline())


def start(runner):
    global engine
    engine = Engine(runner)


def judge(job):
    """({what was compared: number}, [(part, firmware, what, findings or None)]) of one program."""
    name, program = job
    counts, found = Counter(), []
    unnamed, *named = engine(program, False)["imports"]
    if "error" in unnamed:
        counts["import: files refused"] += 1
    else:
        for firmware, own in zip(FIRMWARES, named):
            for how, imported in (("", own or unnamed), (" without a name", own and unnamed)):
                if not imported:
                    continue  # the same as with the name
                claims = imports.compare(program, imported, imports.Import(firmware))
                counts.update(f"import: values {claim[2]}" for claim in claims)
                wrong = imports.wrong(claims)
                if wrong:
                    line, field, _, claim, value = wrong
                    found.append((f"import{how}", firmware, f"line {line}: {field} is {claim}, the model has {value}",
                                  imports.findings(program, imported, firmware, not how)))
    if name.startswith(rewrites.KINDS):
        rewritten = engine(rewrites.marked(program), True)["rewrites"]
        counts["rewrite: rewrites compared" if rewritten else "rewrite: rewrites refused"] += 2 * len(rewrites.MODES)
        for aspect, mode, absolute_e, firmware, what, why in rewrites.judge(program, rewritten):
            found.append((f"rewrite {aspect}", firmware, f"{mode}{', absolute E' * absolute_e}: {what}", why))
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
                del machine.moves[moves:], machine.fans[moves:]
            else:
                machine.set(field, before[field])
                machine.lost = [[" ".join(f for f in machine.names(names) if f != field), reason]
                                for names, reason in machine.lost]
        return None

    machine.obey = obey_otherwise
    return machine


def unchanged(machine):
    return machine


def outcome(part, program, answer, firmware, change):
    """What the comparison says, line by line or rewrite by rewrite; None if there is nothing to compare, or if the source
    does the same as without the change."""
    if part == "import":
        named = answer["imports"][1 + FIRMWARES.index(firmware)] or answer["imports"][0]
        if "error" in named:
            return None
        claims = imports.compare(program, named, change(imports.Import(firmware)))
        return [(*claim[:3], claim[4] if claim[2] == "wrong" and known(claim[4]) else None) for claim in claims]
    marked = rewrites.marked(program)
    source = rewrites.run(marked, firmware, machine=change(rewrites.Machine(firmware)))
    if change is not unchanged and source == rewrites.run(marked, firmware):
        return None
    out, seen = [], set()
    for mode, texts in answer["rewrites"].items():
        for text in texts:
            if (text, mode == "max") not in seen:
                seen.add((text, mode == "max"))
                after = rewrites.run(text.splitlines(), firmware, machine=change(rewrites.Machine(firmware)))
                for name, compare in rewrites.ASPECTS.items():
                    what = compare(source, after, mode)
                    out.append((mode, name, "wrong" if what else "right", what))
    return out


def state_of(before, after):
    """How a cell or rule stands in one program: None if breaking it changes nothing."""
    if after is None or before == after:
        return None
    changed = {a[2] for a, b in zip(before, after) if a != b} or {"right"}  # the broken one ends the print
    return "violates" if "wrong" in changed else "unknown" if changed & {"unknown", "reported"} else "agrees"


WORST = ("violates", "unknown", "agrees", "not checked")


def judge_cells(job):
    """[(part, name of the cell, firmware, field, state)] of one row, neutral command or rule, on the programs of it."""
    kind, name, programs = job
    table, rows = load()
    answers = [(program, engine(program, False), engine(rewrites.marked(program), True) if rewrite else None)
               for rewrite, program in programs]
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
    for part in ("import", "rewrite"):
        for firmware, field, breaks in changes:
            states = []
            for change in breaks:
                state = WORST[-1]
                for n, (program, imported, rewritten) in enumerate(answers):
                    answer = imported if part == "import" else rewritten
                    if answer is None:
                        continue
                    key = part, firmware, n
                    if key not in plain:
                        plain[key] = outcome(part, program, answer, firmware, unchanged)
                    if plain[key]:
                        now = state_of(plain[key], outcome(part, program, answer, firmware, change))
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

def differs_from_cli(dry, runner, programs):
    """The first program of which the CLI says something else than the runner, or None."""
    ask = Engine(runner)
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder) / "program.gcode"

        def cli(*args):
            return subprocess.run([dry, *args], capture_output=True, text=True)

        for flavor in ("klipper", "marlin", "duet"):
            (Path(folder) / flavor).write_text(json.dumps({"firmware": {"flavor": flavor}}))
        for name, program in programs:
            file.write_text("\n".join(program) + "\n")
            answer = ask(program, name.startswith(rewrites.KINDS))
            for flavor, said in zip(("", "klipper", "marlin", "duet"), answer["imports"]):
                profile, said = ["--profile", f"{folder}/{flavor}"] if flavor else [], said or answer["imports"][0]
                done = cli("import-gcode", str(file), *profile)
                if "error" in said:
                    if not done.returncode or said["error"] not in done.stderr:
                        return f"{name}: import-gcode {flavor}"
                    continue
                report = json.loads(cli("review-gcode", str(file), "--json", *profile).stdout)
                reported = [f["source_line"] for f in report["findings"] if f["rule"] == "unmodeled-gcode"]
                if json.loads(done.stdout)["segments"] != said["segments"] or reported != said["reported"]:
                    return f"{name}: import-gcode or review-gcode {flavor}"
            for mode, texts in answer["rewrites"].items():
                for text, absolute in zip(texts, ([], ["--absolute-e"])):
                    if cli("rewrite-gcode", str(file), *rewrites.MODES[mode], *absolute).stdout != text:
                        return f"{name}: rewrite-gcode {mode} {absolute}"
    return None


def unexplained_or_stale(listed):
    for one, number in listed.items():
        if "NEW" in one:
            yield f"NO FINDING EXPLAINS {number} of {one.replace(': NEW', ' on')}"
    for part, known in (("import", imports.KNOWN), ("rewrite", rewrites.KNOWN)):
        for finding, on in known.items():
            for firmware in on:
                if not any(one.startswith(part) and one.endswith(f": {finding} {firmware}") for one in listed):
                    yield f"{part}: {finding} explains nothing on {firmware}, so its entry in KNOWN must go"


def show(name, program):
    counts, found = judge((name, program))
    for part, firmware, what, why in found:
        print(f"{' and '.join(why) if why else 'DIFFERENT'}: {part}: {firmware}: {what}")
    print("\n".join(rewrites.marked(program)))
    for mode, texts in engine(rewrites.marked(program), True)["rewrites"].items() if name.startswith(rewrites.KINDS) else ():
        for text, how in zip(texts, ("", ", absolute E")):
            print(f"--- {mode}{how}\n{text}")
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
    faults, counts, listed, shown = [], Counter(), Counter(), 0
    with ProcessPoolExecutor(min(4, os.cpu_count() or 1), initializer=start, initargs=(runner,)) as pool:
        same = pool.submit(differs_from_cli, dry, runner, programs[::SAMPLE])
        judged_cells = pool.map(judge_cells, cell_jobs(programs))
        for (name, _), (number, found) in zip(programs, pool.map(judge, programs, chunksize=32)):
            counts += number
            for part, firmware, what, why in found:
                listed.update(f"{part}: {finding} {firmware}" for finding in why or ["NEW"])
                if not why and shown < SHOWN:
                    shown += 1
                    print(f"DIFFERENT: {name}: {part}: {firmware}: {what}")
        states = [cell for some in judged_cells for cell in some]
        if same.result():
            faults.append(f"THE RUNNER IS NOT THE CLI: {same.result()}")
    figures = {"compared": dict(sorted(counts.items())), "known": dict(sorted(listed.items())), "cells": {}}
    for part in ("import", "rewrite"):
        for kind, name in (("cell", "cells"), ("rule", "rules")):
            tally = Counter(cell[5] for cell in states if cell[0] == part and (cell[1] == "rule") == (kind == "rule"))
            figures["cells"][f"{part} {name}"] = {state: tally[state] for state in WORST}
    if "--table" in options:
        for part, kind, name, firmware, field, state in states:
            print(f"{part}: {kind} {name}: {firmware}: {field}: {state}")
    print(json.dumps(figures, indent=1))

    faults += unexplained_or_stale(listed)
    missed = [*imports.missed_controls(Engine(runner)(imports.BASE, False)["imports"][0]), *rewrites.missed_controls()]
    faults += [f"NOT NOTICED: {what}" for what in missed]
    number = len(imports.CONTROLS) + len(rewrites.CONTROLS)
    print(f"{number - len(missed)} of {number} wrong answers were noticed")
    if "--write" in options and not faults:
        FIGURES.write_text(json.dumps(figures, indent=1) + "\n")
    elif not FIGURES.is_file() or json.loads(FIGURES.read_text()) != figures:
        faults.append(f"OTHER FIGURES than in {FIGURES.relative_to(ROOT)}: look at each new difference, then --write")
    print("\n".join(faults))
    return int(bool(faults))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
