# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""A Klipper module that writes down what Klipper read and understood. Loaded only by tools/klipper_check.sh
and tools/klipper/local.py.

One JSON value per line: a string for each line of G-code as Klipper takes it up, and after it
[start, end, speed] for each move it became, with X, Y, Z and filament in mm and the speed in mm/s. Moves
are not planned or executed, so the limits and homing state of a particular printer do not matter.

With DRY_STATE=1 there is also an object after each line, with the values of the state that the line changed, or
{"error": ...} for a line that ends a print. DRY_RESET then puts everything back to power-on, so that one run of
Klipper can read many programs; what follows an error is not read before it.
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
        self.states = os.environ.get("DRY_STATE") == "1"
        self.last_state, self.failed, self.fan = {}, False, 0.0
        if self.states:
            self.gcode.register_command("DRY_RESET", self.reset)
            self.gcode._respond_error = self.error
        self.printer.register_event_handler("klippy:ready", self.ready)

    def ready(self):
        self.toolhead = self.printer.lookup_object("toolhead")
        self.gcode_move = self.printer.lookup_object("gcode_move")
        self.gcode_move.set_move_transform(self, force=True)
        if self.states:
            fan = self.printer.lookup_object("fan").fan
            self.set_fan, fan.set_speed_from_command = fan.set_speed_from_command, self.fan_request

    def write(self, value):
        self.out.write(json.dumps(value) + "\n")
        self.out.flush()

    def read(self, commands, need_ack=True):
        for line in commands:
            if not self.states:
                if line.strip():
                    self.write(line.strip())
                self.process([line], need_ack)
                continue
            if not need_ack:  # a line of a macro belongs to the line that called it
                self.process([line], need_ack)
                continue
            if self.failed and line.strip() != "DRY_RESET":
                continue
            self.write(line.strip())
            self.process([line], need_ack)
            state = self.state()
            changed = {k: v for k, v in state.items() if self.last_state.get(k) != v}
            self.last_state = state
            if changed and not self.failed:
                self.write(changed)

    def get_position(self):
        # The toolhead is asked, because homing moves it; it forgets the filament at set_position.
        return [*self.toolhead.get_position()[:3], self.filament]

    def move(self, position, speed):
        position = list(position)
        self.write([self.get_position(), position[:4], speed])
        self.toolhead.set_position(position, "xyz")
        self.filament = position[3]
        self.gcode_move.last_position[:] = position

    # Only with DRY_STATE.

    def error(self, message):
        self.failed = True
        self.write({"error": message})

    def fan_request(self, value):
        self.fan = value
        self.set_fan(value)

    def heaters(self):
        names = ["extruder", "extruder1", "heater_bed"]
        return {name: getattr(self.printer.lookup_object(name), "heater") for name in names}

    def state(self):
        move, arcs = self.gcode_move, self.printer.lookup_object("gcode_arcs")
        heaters = self.heaters()
        return {
            "absolute_coord": move.absolute_coord,
            "absolute_extrude": move.allow_absolute_extrude,
            "last_position": list(move.last_position[:4]),
            "base_position": list(move.base_position[:4]),
            "homing_position": list(move.homing_position[:4]),
            "speed": move.speed,
            "speed_factor": move.speed_factor,
            "extrude_factor": move.extrude_factor,
            "plane": arcs.plane,
            "nozzle": [heaters["extruder"].target_temp, heaters["extruder1"].target_temp],
            "bed": heaters["heater_bed"].target_temp,
            "fan": self.fan,
            "tool": self.toolhead.get_extruder().get_name(),
        }

    def reset(self, gcmd):
        first = self.printer.lookup_object("extruder")
        if self.toolhead.get_extruder() is not first:
            self.toolhead.set_extruder(first, 0.0)
        for heater in self.heaters().values():
            heater.set_temp(0.0)
        self.fan_request(0.0)
        move = self.gcode_move
        move.absolute_coord = move.allow_absolute_extrude = True
        move.base_position[:4] = [0.0] * 4
        move.homing_position[:4] = [0.0] * 4
        move.speed, move.speed_factor, move.extrude_factor = 25.0, 1.0 / 60.0, 1.0
        move.saved_states.clear()
        self.printer.lookup_object("gcode_arcs").plane = 0
        self.printer.lookup_object("firmware_retraction").is_retracted = False
        self.filament = 0.0
        self.toolhead.set_position([0.0] * 4, "xyz")
        move.reset_last_position()
        self.failed, self.last_state = False, {}


def load_config(config):
    return DryTrace(config)
