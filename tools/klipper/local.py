# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Klipper's own G-code handling without Klipper's machine, for a computer that is not Linux:

    python3 -I tools/klipper/local.py KLIPPER_SOURCE FILE.gcode OUT.trace

The parser, moves, arcs, retraction, homing command, extruder, bed, fan and heater commands are Klipper's files,
unchanged. The parts below stand in for motors, heaters and the clock. So this shows what a line does to the
state; that the real program does the same only tools/klipper_check.sh shows, in CI.
"""
import configparser
import importlib
import os
import sys
import threading
import types
from contextlib import nullcontext
from pathlib import Path

HERE = Path(__file__).resolve().parent


class Config:
    def __init__(self, printer, file, section):
        self.printer, self.file, self.section = printer, file, section

    def get_printer(self):
        return self.printer

    def get_name(self):
        return self.section

    def getsection(self, section):
        return Config(self.printer, self.file, section)

    def getfloat(self, name, default=None, **_):
        return self.file.getfloat(self.section, name, fallback=default)


class Printer:
    command_error = config_error = None  # set below, to Klipper's

    def __init__(self):
        self.objects, self.handlers = {}, {}

    def get_start_args(self):
        return {"debuginput": "file", "debugoutput": "none"}

    def get_reactor(self):
        return types.SimpleNamespace(mutex=nullcontext, monotonic=lambda: 0.0)

    def register_event_handler(self, event, handler):
        self.handlers.setdefault(event, []).append(handler)

    def send_event(self, event, *values):
        return [handler(*values) for handler in self.handlers.get(event, [])]

    def lookup_object(self, name, *default):
        return self.objects[name] if name in self.objects else default[0] if default else self.objects[name]

    def load_object(self, config, name):
        return self.objects[name]

    def is_shutdown(self):
        return False

    def request_exit(self, _):
        raise SystemExit("Klipper ends the print")

    def invoke_shutdown(self, message):
        raise SystemExit(message)


class Toolhead:
    """Where the machine stands. Nothing moves; the trace module puts it where Klipper wants it."""
    max_velocity, max_accel, square_corner_velocity, min_cruise_ratio = 1000.0, 10000.0, 5.0, 0.5

    def __init__(self, printer, ends):
        self.printer, self.ends, self.position, self.extruder = printer, ends, [0.0] * 4, None

    def get_position(self):
        return list(self.position)

    def set_position(self, position, _axes=""):
        self.position[:3] = position[:3]
        self.printer.send_event("toolhead:set_position")

    def set_extruder(self, extruder, position):
        self.extruder, self.position[3] = extruder, position

    def get_extruder(self):
        return self.extruder

    def get_kinematics(self):
        return self

    def home(self, homing_state):
        for axis in homing_state.get_axes():
            position = self.get_position()
            position[axis] = self.ends[axis]
            self.set_position(position)
        self.printer.send_event("homing:home_axes", homing_state)

    def set_max_velocities(self, *_):
        return 1.0, 1.0, 1.0, 1.0

    def move(self, *_):
        raise AssertionError("the trace module takes the moves")

    dwell = register_lookahead_callback = lambda self, _: None
    wait_moves = flush_step_generation = clear_homing_state = lambda self, *_: None


def start(source):
    """A printer with the sections of printer.cfg that the trace uses."""
    sys.dont_write_bytecode = True  # leave the source tree as it is
    sys.path.insert(0, str(Path(source, "klippy")))
    for name in ("chelper", "stepper", "mcu", "greenlet"):
        sys.modules[name] = types.ModuleType(name)
    sys.modules["extras.output_pin"] = types.ModuleType("extras.output_pin")
    load = importlib.import_module
    gcode, heaters, extruder, fan = load("gcode"), load("extras.heaters"), load("kinematics.extruder"), load("extras.fan")

    file = configparser.ConfigParser(delimiters=(":", "="), inline_comment_prefixes=("#",))
    file.read(HERE / "printer.cfg", encoding="utf-8")
    printer = Printer()
    printer.command_error = printer.config_error = gcode.CommandError
    config = Config(printer, file, "printer")
    objects = printer.objects
    objects["gcode"] = gcode.GCodeDispatch(printer)
    ends = [file.getfloat(f"stepper_{axis}", "position_endstop") for axis in "xyz"]
    toolhead = objects["toolhead"] = Toolhead(printer, ends)

    class Heater(heaters.Heater):
        def __init__(self, section):
            self.printer, self.name, self.lock, self.target_temp = printer, section, threading.Lock(), 0.0
            self.min_temp, self.max_temp = file.getfloat(section, "min_temp"), file.getfloat(section, "max_temp")
            objects["gcode"].register_mux_command("SET_HEATER_TEMPERATURE", "HEATER", section,
                                                  self.cmd_SET_HEATER_TEMPERATURE)

    class Extruder(extruder.PrinterExtruder):
        def __init__(self, section):
            self.printer, self.name, self.last_position = printer, section, 0.0
            self.heater = objects["heaters"].setup_heater(config.getsection(section), None)
            if section == "extruder":
                toolhead.set_extruder(self, 0.0)
                objects["gcode"].register_command("M104", self.cmd_M104)
                objects["gcode"].register_command("M109", self.cmd_M109)
            objects["gcode"].register_mux_command("ACTIVATE_EXTRUDER", "EXTRUDER", section, self.cmd_ACTIVATE_EXTRUDER)

    class Fan:
        def __init__(self, _):
            self.set_speed_from_command = lambda value: None

    def setup_heater(config, _):
        name = config.get_name()
        objects["heaters"].heaters[name] = Heater(name)
        return objects["heaters"].heaters[name]

    fan.Fan = Fan
    objects["heaters"] = heaters.PrinterHeaters(config)
    objects["heaters"].setup_heater = setup_heater
    objects["gcode_move"] = load("extras.gcode_move").load_config(config)
    objects["homing"] = load("extras.homing").load_config(config)
    objects["extruder"], objects["extruder1"] = Extruder("extruder"), Extruder("extruder1")
    load("toolhead").ToolHeadCommandHelper(config)
    for section in ("heater_bed", "fan", "gcode_arcs", "firmware_retraction"):
        objects[section] = load("extras." + section).load_config(config.getsection(section))
    # Klipper's gcode_macro.py needs Jinja2; the only macro has no templates.
    macro = file.get("gcode_macro DRY_MACRO", "gcode")
    objects["gcode"].register_command("DRY_MACRO", lambda _: objects["gcode"].run_script_from_command(macro))
    sys.path.insert(0, str(HERE))
    objects["dry_trace"] = load("dry_trace").load_config(config)
    printer.send_event("klippy:ready")
    return printer


def main():
    source, program, os.environ["DRY_TRACE"] = sys.argv[1:4]
    process = start(source).lookup_object("gcode")._process_commands
    for line in Path(program).read_text(encoding="utf-8").split("\n")[:-1]:  # Klipper drops a last line without an end
        process([line])


if __name__ == "__main__":
    main()
