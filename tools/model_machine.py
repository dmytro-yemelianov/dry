# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The interpreter of the machine model as tools/engine_model_diff.py uses it: with more to say of a move, and quick."""
import re
from typing import NamedTuple

from interpreter import AXES, CENTRE, Printer, Unknown, known, lift


class Beside(NamedTuple):
    """What a move has besides the fields of `Move`."""
    fan: object
    flow: object
    rapid: bool = False  # G0
    extrudes: bool = False  # has an E, also one that moves nothing
    clockwise: object = None  # None: not an arc
    centre: object = None  # on the axes of the plane
    words: tuple = ()  # the letters of the command
    plane: str = "xy"  # of an arc: its axes in the order in which a turn from the first to the second is counterclockwise


# RepRapFirmware (GCodes.cpp:2499) and Marlin (G2_G3.cpp:64) take the plane of G18 as Z and X, like RS-274, and Klipper
# (gcode_arcs.py:81) as X and Z, so there G2 turns the other way.
TURNS = {"klipper": {}, "marlin": {"xz": "zx"}, "rrf": {"xz": "zx"}}


class Machine(Printer):
    kept = ("state", "stopped", "block", "motion")  # all that a line leaves to the next

    def __init__(self, firmware, bare=False):
        super().__init__(firmware, bare)
        self.beside = []  # of each move of the line
        self.modal, self.motion = False, None  # whether a line without a command repeats the last motion, and which that is

    def line(self, text):
        self.beside = []
        if self.modal and self.motion and re.match(r"\s*[XYZ][\d.+-]", text):
            text = f"{self.motion} {text}"
        return super().line(text)

    def move(self, kind):
        self.motion = self.command_now.name
        super().move(kind)

    def record(self, kind, start, filament, feedrate):
        super().record(kind, start, filament, feedrate)
        words, tool = self.command_now.words, self.state["tool"]
        arc = (self.command_now.name == "G2", self.centre(start)) if kind == "arc" else (None, None)
        self.beside.append(Beside(self.state["fan"], self.of_tool("flow", tool), self.command_now.name == "G0", "E" in words, *arc,
                                  tuple(words), self.turns()))

    def turns(self):
        plane = self.state["plane"]
        return TURNS[self.firmware].get(plane, plane) if known(plane) else "xy"

    def centre(self, start):
        plane = self.state["plane"]
        if not known(plane):
            return plane
        if "R" in self.command_now.words:
            return Unknown("given by a radius")
        return tuple(lift(lambda at, by: at + (by or 0), start[AXES.index(axis)], self.value(letter + " * units"))
                     for axis, letter in zip(plane, CENTRE[plane]))

    def perhaps(self, moves, reason):
        super().perhaps(moves, reason)
        nothing = Unknown(reason)
        self.beside[moves:] = [Beside(nothing, nothing, b.rapid, b.extrudes, *[nothing if b.centre else None] * 2, b.words, b.plane)
                               for b in self.beside[moves:]]


class Step(NamedTuple):
    line: object  # Line
    beside: list  # of each move
    after: object  # Place
    moving: list  # (move, what is beside it) of the moves that go somewhere or change the filament
    pushing: list  # the moves that change the filament
    notes: dict  # what others work out from it once


class Place:
    """What a line leaves to the next, and the lines that were already run from here."""

    def __init__(self, machine):
        self.left = {name: getattr(machine, name) for name in machine.kept}
        self.next = {}


class Remembered:
    """A machine that does not run a line twice from the same state, because the same programs begin and end alike."""
    MOST = 20_000  # places remembered

    def __init__(self, machine):
        self.machine, self.places = machine, {}
        self.start = self.place()

    def place(self):
        key = tuple(tuple(tuple(v.items()) if isinstance(v, dict) else v for v in left.values()) if isinstance(left, dict) else left
                    for left in (getattr(self.machine, name) for name in self.machine.kept))
        return self.places.get(key) or self.places.setdefault(key, Place(self.machine))

    def go_to(self, place):
        """The machine as it was there."""
        for name, value in place.left.items():
            setattr(self.machine, name, value)
        return self.machine

    def run(self, lines):
        """The step of each line."""
        if len(self.places) > self.MOST:
            self.places = {}
            self.go_to(self.start)
            self.start = self.place()
        place, steps = self.start, []
        for text in lines:
            step = place.next.get(text)
            if step is None:
                line = self.go_to(place).line(text)
                step = place.next[text] = Step(
                    line, self.machine.beside, self.place(),
                    [(m, b) for m, b in zip(line.moves, self.machine.beside)
                     if m.filament != 0 or m.start != m.end or not all(map(known, m.start)) or m.kind == "arc"],
                    [m for m in line.moves if m.filament != 0], {})
            steps.append(step)
            place = step.after
        return steps
