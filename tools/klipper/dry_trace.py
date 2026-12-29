# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""A Klipper module that writes down what Klipper read and understood. Loaded only by tools/klipper_check.sh.

One JSON value per line: a string for each line of G-code as Klipper takes it up, and after it
[start, end, speed] for each move it became, with X, Y, Z and filament in mm and the speed in mm/s. Moves
are not planned or executed, so the limits and homing state of a particular printer do not matter.
"""
import json
import os


class DryTrace:
    def __init__(self, config):
        self.printer = config.get_printer()
        self.out = open(os.environ["DRY_TRACE"], "w")
        self.filament = 0.0
        self.gcode = self.printer.lookup_object("gcode")
        self.process = self.gcode._process_commands
        self.gcode._process_commands = self.read
        self.printer.register_event_handler("klippy:ready", self.ready)

    def ready(self):
        self.toolhead = self.printer.lookup_object("toolhead")
        self.gcode_move = self.printer.lookup_object("gcode_move")
        self.gcode_move.set_move_transform(self, force=True)

    def write(self, value):
        self.out.write(json.dumps(value) + "\n")
        self.out.flush()

    def read(self, commands, need_ack=True):
        for line in commands:
            if line.strip():
                self.write(line.strip())
            self.process([line], need_ack)

    def get_position(self):
        # The toolhead is asked, because homing moves it; it forgets the filament at set_position.
        return [*self.toolhead.get_position()[:3], self.filament]

    def move(self, position, speed):
        position = list(position)
        self.write([self.get_position(), position[:4], speed])
        self.toolhead.set_position(position, "xyz")
        self.filament = position[3]
        self.gcode_move.last_position[:] = position


def load_config(config):
    return DryTrace(config)
