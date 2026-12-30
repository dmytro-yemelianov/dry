# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""What verify says of a program against the machine model; tools/engine_model_diff.py runs it.

LIMITS is one profile with a limit for every rule that G-code can break. For each move that the interpreter makes on a
firmware `verdicts` says whether the limit is broken, kept or not known, from the text of docs/11-profiles-and-reports.md
and not from the engine. Dry's review of the same file, by the route of `dry review-gcode --profile`, names for each rule
the lines that break it and the lines that it did not check. One line under one rule is

  broken     both say so
  kept       both say so, or the rule is not about a move like this
  open       Dry says that it did not check it
  false      Dry reports a limit that the firmware keeps
  MISSED     the firmware breaks the limit and Dry passes it
  guessed    nobody can say it of the firmware, and Dry reports it (`alarm`) or passes it (`pass`). Worse if import has
             reported no line up to there, for then nothing in the review says that something is not known
  reported   one of the last three, but import names the line as one that it did not read in full, which is honest

The severity of a finding must be that of the table in docs/11.

RULES says of every rule of crates/core/src/verify.rs whether it is compared; a test holds it to the source. A line after the
one that ends the print is not compared. Not compared either: the message of a finding.
"""
import math
import re
from collections import Counter
from pathlib import Path

import import_model_diff as imports
from interpreter import AXES, Move, Unknown, known
from model_machine import Beside

AREA = imports.AREA
FIRMWARES = imports.FIRMWARES
# Each limit stands between two values that the programs have, so that some just keep it and some just break it.
X, Y, Z = (4.5, 75.0), (8.5, 30.0), (0.15, 0.45)  # moves end at X4, 5, 75 and 80, Y8, 9, 30 and 32, Z0.1, 0.2, 0.4 and 0.5
FLOW = 6.0  # mm3/s; beads have 5.9, 6 and 6.1
SPEED = (1000.0, 1400.0)  # F900, F1200 and F1500
COLD = 195.0  # the heads print at 200, a tool is heated to 190, and `print` never heats
WITHDRAWN, WITHDRAWS = 0.7, 2000.0  # E-0.5 and E-0.8, F1920 and F2400
TRAVEL = 2.5  # ORDINARY travels 1.4 and, twice, 2.8 mm
FIRST_HEIGHT = (0.1, 0.25)  # the bead has 0.3 everywhere, so this shows only which moves are on that layer
FIRST_SPEED = (950.0, 1700.0)  # F900, F1200, F1500 and F1800
TURNS, CORNER = 42.0, 16.0  # mm/s2 and mm/s; arcs have 40 and 44.1, and corners are taken at 15 (F900) and 20 mm/s
WIDTH, HEIGHT, BEAD = 0.8, 0.3, 0.1  # a bead of 10 mm takes 1 mm of filament
LIMITS = {
    "machine": {"build_volume": [X, Y, Z], "feedrate_range": SPEED,
                "kinematics": {"max_acceleration_mm_s2": TURNS, "max_junction_velocity_mm_s": CORNER}},
    "material": {"max_volumetric_flow_mm3_s": FLOW, "min_nozzle_temperature_c": COLD},
    "process": {"line_width": WIDTH, "layer_height": HEIGHT, "bead_volume_tolerance": BEAD, "monotonic_z": True,
                "max_retraction_distance": WITHDRAWN, "max_retraction_speed": WITHDRAWS, "max_travel_without_retraction": TRAVEL,
                "first_layer_height_range": FIRST_HEIGHT, "first_layer_speed_range": FIRST_SPEED},
}

IR = "about IR that disagrees with itself, which no G-code says; import must never cause it, so any such finding is false"
MILL = "G-code of a printer has no word for it"
# Every rule: how a move is judged, or why it is not compared.
RULES = {
    "bounds": "compared", "max-flow": "compared", "speed": "compared", "monotonic-z": "compared", "cold-extrusion": "compared",
    "retraction-distance": "compared", "retraction-speed": "compared", "travel-without-retraction": "compared",
    "first-layer-height": "compared", "first-layer-speed": "compared", "peak-acceleration": "compared",
    "junction-velocity": "compared", "bead-volume": "compared", "travel-extrudes": "compared",
    "continuity": "compared",  # no firmware breaks it: a machine goes on from where it is
    "finite": IR, "bead": IR, "arc-radius": IR, "negative-quantity": IR, "segment-length": IR,
    "arc-length": IR, "filament-consistency": IR,
    "orientation-not-unit": MILL, "rotary-travel": MILL, "rotary-feed": MILL, "orientation-reachability": MILL,
    "laser-power-during-travel": MILL,
    "unmodeled-gcode": "by tools/import_model_diff.py, for every line that import does not apply",
    "not-checked": "as the state `open` of the other rules",
}
# The ends of a limit that has several; a program must break each.
ENDS = {"bounds": [f"{axis} {side}" for axis in "XYZ" for side in ("below", "above")],
        "speed": ["below", "above"], "first-layer-speed": ["below", "above"]}
UNBREAKABLE = ("continuity",)
# No program has to leave these open. `travel-extrudes` asks for nothing. For `cold-extrusion` a missing temperature is an
# error; it is open only without a named firmware, where firmwares push different amounts, and `cells` counts reviews with
# one. `continuity` may be open by docs/11, if a place gets lost between two moves, but import never loses one (F32, F57).
NEVER_OPEN = ("cold-extrusion", "travel-extrudes", "continuity")
SEVERITY = dict(re.findall(r"^\| `([a-z-]+)` \| \**(error|warning)\** \|",
                           (Path(__file__).resolve().parent.parent / "docs/11-profiles-and-reports.md").read_text(encoding="utf-8"), re.M))
COMPARED = [rule for rule, how in RULES.items() if how == "compared"]
# The open findings that are verify's own, besides those of import in import_model_diff.KNOWN, which show here too: which
# lines a program must have for it. What each does stands where its name is asked for below.
KNOWN = {
    "F76": r"(?i)M10[49]", "F96": r"(?i)\bG0*0\b.*E", "F97": r"(?i)E|M221", "F98": r"E", "F99": r"(?i)[GMT]", "F100": r"(?i)G0*[01]",
}


# Three values: True, False, and None for "nobody knows". A limit is also broken "below" or "above", which counts as True.

def both(*parts):
    return False if False in parts else None if None in parts else next((p for p in parts if p is not True), True)


def outside(value, limits):
    return None if value is None else "below" if value < limits[0] else "above" if value > limits[1] else False


class Motion:
    """What the rules ask of one move. A number that is not known is None."""

    def __init__(self, move, beside, some):
        def plain(value):
            return value if known(value) and value != "none" else None
        self.arc = move.kind == "arc"
        self.start, self.end = [*map(plain, move.start)], [*map(plain, move.end)]
        self.unstated = [not known(at) and at.reason == "never stated" for at in move.end]
        self.never_from = [not known(at) and at.reason == "never stated" for at in move.start]
        self.sets = [axis.upper() in beside.words for axis in AXES]
        self.plane = [AXES.index(axis) for axis in beside.plane]
        self.centre = beside.centre if self.arc and known(beside.centre) and all(map(known, beside.centre)) else None
        if self.centre:  # it comes with the axes in the order of the alphabet
            self.centre = [at for _, at in sorted(zip(sorted(self.plane), self.centre), key=lambda one: self.plane.index(one[0]))]
        self.clockwise = beside.clockwise
        self.filament, self.speed, self.flow = plain(move.filament), plain(move.feedrate), plain(beside.flow)
        self.cold = True if self.unheated(move) else outside(plain(move.temperature), (COLD, math.inf))
        self.idle = False  # the firmware makes no move at all
        self.rapid = beside.rapid
        self.no_bead = "F96" in some and self.rapid
        self.no_travel = "F97" in some and beside.extrudes and not self.rapid
        self.pushes = None if self.filament is None else self.filament > 0
        self.moves = self.has_path()
        self.length = self.path_length()

    @staticmethod
    def unheated(move):
        """The rule asks that a temperature is stated: without one a push is an error."""
        return not known(move.temperature) and move.temperature.reason == "never stated"

    def has_path(self):
        if self.arc:
            return True
        steps = [False if not sets else None if None in (a, b) else a != b
                 for sets, a, b in zip(self.sets, self.start, self.end)]
        return True if True in steps else None if None in steps else False

    def angles(self):
        """Radius, first angle and the angle turned through with its sign, in its plane."""
        if self.centre is None or None in (at := [p[k] for p in (self.start, self.end) for k in self.plane]):
            return None
        ax, ay, bx, by = (a - b for a, b in zip(at, self.centre * 2))
        if not ax and not ay:
            return None
        first, sign = math.atan2(ay, ax), -1 if self.clockwise else 1
        turn = sign * (math.atan2(by, bx) - first) % math.tau
        return math.hypot(ax, ay), first, sign * (math.tau if min(turn, math.tau - turn) < 1e-9 else turn)

    def steps(self):
        """The way on each axis; one that the move does not name is not moved."""
        return [0 if a == b or not sets else None if None in (a, b) else b - a
                for sets, a, b in zip(self.sets, self.start, self.end)]

    def across(self):
        """The axis that is not in the plane of the arc."""
        return 3 - sum(self.plane)

    def in_space(self, first, second, across):
        point = [across] * 3
        point[self.plane[0]], point[self.plane[1]] = first, second
        return point

    def path_length(self):
        steps = self.steps()
        if self.arc:
            arc = self.angles()
            return None if arc is None or steps[self.across()] is None else math.hypot(arc[0] * arc[2], steps[self.across()])
        return None if None in steps else math.hypot(*steps)

    def least_length(self):
        """Of the known axes."""
        steps = [s or 0 for s in self.steps()]
        arc = self.arc and self.angles()
        return math.hypot(arc[0] * arc[2], steps[self.across()]) if arc else math.hypot(*steps)

    def tangents(self):
        """The directions at both ends, or None."""
        steps = self.steps()
        if None in steps or not self.length:
            return None
        if not self.arc:
            return [[s / self.length for s in steps]] * 2
        radius, first, turn = self.angles()
        def along(angle):
            way = math.copysign(radius * abs(turn), turn)
            return [part / self.length for part in self.in_space(-math.sin(angle) * way, math.cos(angle) * way, steps[self.across()])]
        return [along(first), along(first + turn)]

    # The rules that need nothing but the move.

    def bounds(self):
        points = [self.start, self.end]
        arc = self.arc and self.angles()
        if arc:
            radius, first, turn = arc
            for quarter in range(4):
                angle = quarter * math.pi / 2
                if (angle - first) * math.copysign(1, turn) % math.tau <= abs(turn):
                    points.append(self.in_space(self.centre[0] + radius * math.cos(angle), self.centre[1] + radius * math.sin(angle), None))
        for point in points:
            for axis, p, limits in zip("XYZ", point, (X, Y, Z)):
                if outside(p, limits):
                    return f"{axis} {outside(p, limits)}"
        # An axis that the file has not stated does not matter while the machine only travels or primes in place.
        excused = self.filament == 0 or self.pushes and self.moves is False
        asked = [at is None and not (never and excused) for at, never in zip(self.end, self.unstated)]
        return None if self.moves is not False and (any(asked) or self.arc and not arc) else False

    def rate(self):
        return None if None in (self.length, self.speed, self.filament) else AREA * self.filament * self.speed / 60 / self.length

    def max_flow(self):
        if not both(self.pushes, self.moves):
            return both(self.pushes, self.moves)
        return outside(self.rate(), (0, FLOW))

    def deposits(self):
        return False if self.no_bead else both(self.pushes, self.moves)

    def speed_range(self):
        return both(self.deposits(), outside(self.speed, SPEED))

    def monotonic(self):
        if not self.sets[2] or self.never_from[2]:
            return False  # there is no earlier Z to fall from
        return None if None in (self.start[2], self.end[2]) else self.end[2] < self.start[2]

    def withdraws(self, value, limit):
        """A retraction in place; docs/14 says why no prime is judged, and a wipe is another act."""
        still = None if self.moves is None else not self.moves
        back = None if self.filament is None else self.filament < 0
        return both(still, back, outside(value, (-math.inf, limit)))

    def acceleration(self):
        if not self.arc:
            return False
        arc = self.angles()
        return outside((self.speed / 60) ** 2 / arc[0], (0, TURNS)) if arc and self.speed is not None else None

    def bead(self):
        if self.arc or not self.deposits():
            return not self.arc and self.deposits()
        if None in (self.length, self.filament, self.flow):
            return None
        should = self.length * WIDTH * HEIGHT * self.flow
        return abs(AREA * self.filament - should) > BEAD * should

    def alone(self):
        return {
            "bounds": self.bounds(), "max-flow": self.max_flow(), "speed": self.speed_range(), "monotonic-z": self.monotonic(),
            "cold-extrusion": both(self.pushes, self.cold),
            "retraction-distance": self.withdraws(self.filament and -self.filament, WITHDRAWN),
            "retraction-speed": self.withdraws(self.speed, WITHDRAWS), "peak-acceleration": self.acceleration(),
            "bead-volume": self.bead(), "travel-extrudes": both(self.rapid, self.pushes),
        }


def travel_runs(motions):
    """Of each move whether with it a way without filament gets too long; one run is reported once."""
    withdrawn, way, certain, told = True, 0, True, False
    for motion in motions:
        verdict = False
        if motion.filament is None:
            withdrawn, certain = None, False
            verdict = None
        elif motion.filament < 0:
            withdrawn = True
        elif motion.filament > 0:
            withdrawn, way, certain, told = False, 0, True, False
        elif motion.moves is not False and not motion.no_travel:
            way += motion.least_length()
            certain = certain and motion.length is not None
            if not told and not withdrawn:
                verdict = withdrawn if way > TRAVEL and withdrawn is None else True if way > TRAVEL else False if certain else None
                told = verdict is True
        yield verdict


def first_layers(motions):
    """Of each move whether it prints on the lowest layer."""
    beads = [motion.deposits() for motion in motions]
    lowest = min((m.end[2] for m, bead in zip(motions, beads) if bead and m.end[2] is not None), default=math.inf)
    maybe = min((m.end[2] for m, bead in zip(motions, beads) if bead is None and m.end[2] is not None), default=math.inf)
    for motion, bead in zip(motions, beads):
        z = motion.end[2]
        on_it = None if z is None else z < min(lowest, maybe) + 1e-4
        yield both(bead, on_it if on_it is not False or z >= lowest + 1e-4 else None)


def corners(motions):
    """Of each bead whether it is entered too fast for the change of direction, as docs/11 has it."""
    before = None
    for motion in motions:
        if motion.idle:
            yield False
            continue
        bead, verdict = motion.deposits(), False
        if before and bead is not False:
            gap = [False if a is None and b is None else None if None in (a, b) else abs(a - b) > 0.1
                   for a, b in zip(before.end, motion.start)]
            ways, speeds = (before.tangents(), motion.tangents()), (before.speed, motion.speed)
            if True in gap:
                verdict = False
            elif None in gap or None in ways or None in speeds or bead is None:
                verdict = None
            else:
                half = math.sqrt(max(0, 1 + sum(a * b for a, b in zip(ways[0][1], ways[1][0]))) / 2)
                verdict = half < 1 - 1e-12 and min(speeds) / 60 > CORNER * math.sqrt((math.sqrt(2) - 1) * half / (1 - half))
        before = motion if bead else None
        yield verdict


def gaps(motions):
    """Of each move whether it starts elsewhere than the one before it ended."""
    before = [None] * 3
    for motion in motions:
        yield any(None not in (a, b) and abs(a - b) > 1e-6 * max(1, abs(a), abs(b)) for a, b in zip(before, motion.start))
        before = [a if b is None else b for a, b in zip(before, motion.end)]


def as_imported(segment):
    """A segment as if the interpreter had made it."""
    def value(claim):
        return Unknown("not stated") if claim is None else claim
    start, end = (tuple(map(value, segment[side])) for side in ("start", "end"))
    move = Move(segment["kind"], start, end, value(segment["filament"]), segment["speed"] or value(None), segment.get("tool"),
                value(segment.get("temperature")))
    return move, Beside(segment.get("fan"), segment.get("flow", 1), segment["travel"] and not segment.get("at_feed"),
                        not segment["travel"], segment["clockwise"], segment["centre"],
                        tuple(axis.upper() for axis, at in zip(AXES, segment["end"]) if at is not None))


def standing(machine, step, some):
    here = machine.go_to(step.after)
    place = here.machine()
    motion = Motion(Move("line", place, place, 0, here.state["feedrate"], None, None), Beside(None, None), some)
    motion.idle = "F100" not in some
    return motion


def verdicts(steps, machine, imported, some=()):
    """{rule: {line: broken, kept or None}} of a program that ran, and the line that ended the print or None. `some`: the
    findings of KNOWN by which verify takes the program otherwise. What was imported matters only for them, and for a line
    that moves nothing, like G1 F900: if import makes a segment of it, that is judged at the place where the machine stands."""
    motions, lines, alone = [], [], []
    of_line, reported = {}, reports(imported)
    for segment, line in zip(imported["toolpath"]["segments"], imported["segment_source_lines"]):
        of_line.setdefault(line, []).append(segment)
    ended = None
    for number, step in enumerate(steps, 1):
        if step.line.stopped:
            ended = number
            break
        instead = "F99" in some and number in reported
        if step.line.moves or number in of_line:
            if instead:  # what comes after the line is judged as if import had read it in full
                made = [Motion(*as_imported(segment), some) for segment in of_line.get(number, [])]
                judged = [motion.alone() for motion in made]
            else:
                if some not in step.notes:
                    made = [Motion(*pair, some) for pair in zip(step.line.moves, step.beside)] or [standing(machine, step, some)]
                    step.notes[some] = made, [motion.alone() for motion in made]
                made, judged = step.notes[some]
            if "F76" in some and any(segment.get("temperature") is None for segment in of_line.get(number, [])):
                judged = [{**one, "cold-extrusion": motion.pushes} for motion, one in zip(made, judged)]
            motions += made
            alone += judged
            lines += [number] * len(made)
    of = {rule: {} for rule in COMPARED}
    first = [*first_layers(motions)]
    if "F98" in some:  # what a bead at an unknown height leaves open is dropped with the first known layer
        known_layer = any(on_it for on_it in first)
        first = [False if on_it is None and known_layer and motion.end[2] is None and motion.speed is None else on_it
                 for on_it, motion in zip(first, motions)]
    late = {
        "continuity": gaps(motions),
        "travel-without-retraction": travel_runs(motions), "junction-velocity": corners(motions),
        "first-layer-height": [both(on_it, outside(HEIGHT, FIRST_HEIGHT)) for on_it in first],
        "first-layer-speed": [both(on_it, outside(motion.speed, FIRST_SPEED)) for on_it, motion in zip(first, motions)],
    }
    def add(rule, line, verdict):
        old = of[rule].get(line, False)
        of[rule][line] = old or verdict or (None if None in (old, verdict) else False)
    for rule, found in late.items():
        for line, verdict in zip(lines, found):
            add(rule, line, verdict)
    for line, judged in zip(lines, alone):
        for rule, verdict in judged.items():
            add(rule, line, verdict)
    return of, ended


def reports(imported):
    return {left["source_line"] for left in imported["unmodeled_commands"]}


def compare(program, machine, imported, review, some=()):
    """[(line, rule, state)] of every line under every rule."""
    steps, reported = machine.run(program), reports(imported)
    of, ended = verdicts(steps, machine, imported, some)
    out = []
    for rule, by_line in of.items():
        broken, open_ = (set(review[part].get(rule, ())) for part in ("findings", "unchecked"))
        for line in sorted({*by_line, *broken, *open_}):
            if ended and line >= ended:
                continue
            end, says = by_line.get(line, False), line in broken
            truth = None if end is None else bool(end)
            if says == truth:
                state = "kept" if not says else f"broken: {end}" if rule in ENDS else "broken"
            else:
                state = f"guessed: {'alarm' if says else 'pass'}" if truth is None else "false" if says else "MISSED"
                if line in reported:
                    state = f"reported: {state}"
                elif truth is None and line < min(reported, default=math.inf):
                    state += ", nothing reported"
            if line in open_ and not says:
                state = "open"
            out.append((line, rule, state))
    for rule in review["findings"].keys() - of.keys():
        out += [(line, rule, "false") for line in review["findings"][rule] if not (ended and line >= ended)]
    return out


WRONG = ("MISSED", "false", "guessed")


def kind(state):
    return state.split(":")[0]


def other_severities(review):
    """What the review gives another severity than docs/11."""
    return [f"{rule} is of severity {severity}, not {SEVERITY.get(rule)}" for rule, severity in review["severities"]
            if severity != SEVERITY.get(rule)]


def explained(program, imported, review, firmware, states, named=True, of_import=()):
    """(state, line, rule, findings) of the first line of each wrong state: the findings that together explain what is wrong
    with this state in the program, none of them needless, or None. `of_import`: those that explain what import says of it,
    which mostly are enough."""
    first = {}
    for line, rule, state in sorted(states):
        if kind(state) in WRONG:
            first.setdefault(kind(state), (line, rule))
    if not first:
        return
    text, left = "\n".join(program), {}
    own = [f for f, needs in KNOWN.items() if re.search(needs, text)]
    others = [f for f, on in imports.KNOWN.items() if firmware in on and (named or f != "F93")
                   and any(re.search(on[firmware].needs, line) for line in program)]

    def explain(some, state):
        if some not in left:
            machine = imports.machine_for(firmware, tuple(f for f in some if f not in KNOWN), program)
            left[some] = {kind(one[2]) for one in compare(program, machine, imported, review, tuple(f for f in some if f in KNOWN))}
        return state not in left[some]

    for state, (line, rule) in first.items():
        tries = (of_import, (*own, *of_import), (*own, *others))
        some = next((some for some in tries if explain(some, state)), None)
        for finding in some or ():
            fewer = tuple(f for f in some if f != finding)
            if explain(fewer, state):
                some = fewer
        yield state, line, rule, some


def cells(tally):
    """{(rule, firmware): state} of what `compare` said of all programs, tally = {(rule, firmware, state): lines}."""
    for rule in COMPARED:
        for firmware in FIRMWARES:
            number = Counter()
            for (of, on, state), lines in tally.items():
                if (of, on) == (rule, firmware):
                    number[kind(state)] += lines
            ends = [f"broken: {end}" for end in ENDS[rule]] if rule in ENDS else ["broken"]
            both_sides = number["kept"] and (rule in UNBREAKABLE or all(tally[rule, firmware, end] for end in ends))
            both_sides = both_sides and (number["open"] or rule in NEVER_OPEN)
            yield rule, firmware, ("not checked" if not both_sides else "violates" if any(number[w] for w in WRONG)
                                   else "unknown" if number["open"] or number["reported"] else "agrees")


# For each rule a print by hand, with a line that keeps it, one that breaks it and, after a macro that may change
# everything, one of which nobody can say it. BEFORE stands in front of each.
BEFORE = ["G21", "G90", "M83", "M104 S200", "G1 X10 Y10 Z0.3 F900"]
MACRO = "START_PRINT"
CONTROLS = {
    "bounds": ["G1 X20 E1 ;kept", "G1 X80 E7 ;broken", MACRO, "G1 X20 E1 ;open"],
    "max-flow": ["G1 X20 E1 ;kept", "G1 X30 E5 ;broken", MACRO, "G1 X20 E1 ;open"],
    "speed": ["G1 X20 E1 F1200 ;kept", "G1 X30 E1 F1500 ;broken", MACRO, "G1 X20 E1 ;open"],
    "monotonic-z": ["G1 X20 Z0.4 E1 ;kept", "G1 X30 Z0.3 E1 ;broken", MACRO, "G1 X20 Z0.2 E1 ;open"],
    "cold-extrusion": ["G1 X20 E1 ;kept", "M104 S190", "G1 X30 E1 ;broken", MACRO, "G1 X20 E1 ;open"],
    "retraction-distance": ["G1 E-0.6 ;kept", "G1 E-0.8 ;broken", MACRO, "G1 E-0.8 ;open"],
    "retraction-speed": ["G1 E-0.6 F1900 ;kept", "G1 E-0.6 F2100 ;broken", MACRO, "G1 E-0.6 ;open"],
    "travel-without-retraction": ["G1 E0.1", "G1 X12 ;kept", "G1 X14 ;broken", MACRO, "G1 X60 E1 ;open"],
    "first-layer-height": ["G1 X20 Z0.4 E1 ;kept", "G1 X30 Z0.3 E1 ;broken", MACRO, "G1 X20 E1 ;open"],
    "first-layer-speed": ["G1 X20 E1 F1500 ;kept", "G1 X30 E1 F1800 ;broken", MACRO, "G1 X20 E1 ;open"],
    "peak-acceleration": ["G2 X30 Y10 I10 J0 E3 F1200 ;kept", "G2 X49 Y10 I9.5 J0 E3 ;broken",
                          "G2 X49.2 Y10 I0.1 J0 ;broken", "G18", "G2 X49.4 Z0.3 I0.1 K0 E1 ;broken", MACRO, "G2 X50 Y10 I2 J0 E1 ;open"],
    "junction-velocity": ["G1 X20 E1 F1200 ;kept", "G1 Y20 E1 ;broken", MACRO, "G1 Y25 E1 ;open"],
    "bead-volume": ["G1 X20 E1 ;kept", "G1 X30 E1.2 ;broken", MACRO, "G1 X20 E1 ;open"],
    "travel-extrudes": ["G0 X20 ;kept", "G0 X30 E1 ;broken", MACRO, "G0 X20 E1 ;open"],
    "continuity": ["G1 X20 E1 ;kept"],
}
ALARMS = [(rule, what) for rule, lines in CONTROLS.items() for what in ("false", "MISSED", "guessed")[:1 if len(lines) == 1 else 3]]
CONTROL_NUMBER = len(ALARMS) + 2


def missed_controls():
    """What a wrong verify could say of a rule without being noticed."""
    nothing = {"toolpath": {"segments": []}, "segment_source_lines": [], "unmodeled_commands": []}

    def said(program, rule, broken, open_):
        found = compare(program, imports.machine_for("klipper"), nothing, {"findings": {rule: broken}, "unchecked": {rule: open_}})
        return {(line, kind(state)) for line, of, state in found if of == rule and kind(state) in WRONG}

    for rule, what in ALARMS:
        program = [*BEFORE, *CONTROLS[rule]]
        kept, broken, open_ = ([n for n, line in enumerate(program, 1) if line.endswith(is_)] for is_ in (";kept", ";broken", ";open"))
        if said(program, rule, broken, open_):
            yield f"{rule}: the truth is not right: {said(program, rule, broken, open_)}"
        wrong = {"false": ([*broken, *kept], open_, kept), "MISSED": ([], open_, broken), "guessed": (broken, [], open_)}[what]
        if said(program, rule, *wrong[:2]) != {(line, what) for line in wrong[2]}:
            yield f"{rule}: a review that is {what}"
    if said([*BEFORE, "G1 X20 E1"], "bead", [6], []) != {(6, "false")}:
        yield "an alarm about IR"
    if not other_severities({"severities": [["bounds", "warning"]]}) or other_severities({"severities": [["bounds", "error"]]}):
        yield "an error that is only a warning"
