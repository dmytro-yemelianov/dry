// Generated from conformance/machine-model/effects.toml by rust_table.py --write; do not edit.
//! What every command does on Klipper, Marlin and RepRapFirmware, in this order.

use super::cell::*;
use super::state::{Distance, Feed, Field, Kind, Mode, PerTool, Plane, State, Tool};
use super::Value::{Known, Unknown};

pub const EVERYTHING: &[Field] = &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Units, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted];

pub static RULES: [Rules; 3] = [
    Rules {
        quotes_hide: false,
        either_case: true,
        checksum: Checksum::Word,
        line_number: LineNumber::ToTheNextLetter,
        every_command: false,
        names: Names::Text,
        subcode_counts: true,
        first_counts: false,
        whole_number: true,
        exponents: false,
        no_number: NoNumber::Stops,
        no_number_in_move: NoNumber::Stops,
        moves: &["G0", "G1", "G2", "G3"],
        text_commands: &["M117", "M118", "M23"],
        length: 0,
        control_flow: &[],
        distance_governs_e: true,
        relative_e_counts: true,
        every_move_scaled: true,
        flow_per_tool: false,
        no_tool_no_filament: false,
    },
    Rules {
        quotes_hide: false,
        either_case: false,
        checksum: Checksum::Cut,
        line_number: LineNumber::Number,
        every_command: false,
        names: Names::Spaced,
        subcode_counts: false,
        first_counts: false,
        whole_number: false,
        exponents: false,
        no_number: NoNumber::Absent,
        no_number_in_move: NoNumber::Absent,
        moves: &["G0", "G1", "G2", "G3"],
        text_commands: &["M23", "M28", "M30", "M117", "M118", "M928"],
        length: 95,
        control_flow: &[],
        distance_governs_e: false,
        relative_e_counts: true,
        every_move_scaled: true,
        flow_per_tool: true,
        no_tool_no_filament: false,
    },
    Rules {
        quotes_hide: true,
        either_case: true,
        checksum: Checksum::Verify,
        line_number: LineNumber::Digits,
        every_command: true,
        names: Names::Signed,
        subcode_counts: true,
        first_counts: true,
        whole_number: false,
        exponents: true,
        no_number: NoNumber::Refused,
        no_number_in_move: NoNumber::Stops,
        moves: &["G0", "G1", "G2", "G3"],
        text_commands: &["M23", "M28", "M30", "M32", "M36", "M37", "M38", "M117"],
        length: 0,
        control_flow: &["if", "elif", "else", "while", "break", "continue", "abort", "skip", "var", "global", "set", "echo"],
        distance_governs_e: false,
        relative_e_counts: false,
        every_move_scaled: false,
        flow_per_tool: true,
        no_tool_no_filament: true,
    },
];

/// The state at the start of a job, when nobody asked the printer.
pub const START: [State; 3] = [
    State {
        numbers: [
            Unknown("never stated"), // x
            Unknown("never stated"), // y
            Unknown("never stated"), // z
            Known(0.0), // ox
            Known(0.0), // oy
            Known(0.0), // oz
            Known(0.0), // hx
            Known(0.0), // hy
            Known(0.0), // hz
            Known(1.0), // units
            Known(0.0), // e
            Unknown("never stated"), // feedrate
            Unknown("never stated"), // bed
            Unknown("never stated"), // fan
            Known(1.0), // speed
            Known(0.0), // retracted
        ],
        distance: Unknown("config.g or an earlier job may have changed the mode"),
        e_mode: Unknown("config.g or an earlier job may have changed the mode"),
        f_mode: Known(Feed::Rate),
        plane: Known(Plane::Xy),
        tool: Known(Tool::Number(0.0)),
        nozzle: PerTool::all(Unknown("never stated")),
        flow: PerTool::all(Known(1.0)),
        block: None,
        stopped: Known(None),
    },
    State {
        numbers: [
            Unknown("never stated"), // x
            Unknown("never stated"), // y
            Unknown("never stated"), // z
            Known(0.0), // ox
            Known(0.0), // oy
            Known(0.0), // oz
            Known(0.0), // hx
            Known(0.0), // hy
            Known(0.0), // hz
            Known(1.0), // units
            Known(0.0), // e
            Unknown("never stated"), // feedrate
            Unknown("never stated"), // bed
            Unknown("never stated"), // fan
            Known(1.0), // speed
            Known(0.0), // retracted
        ],
        distance: Unknown("config.g or an earlier job may have changed the mode"),
        e_mode: Unknown("config.g or an earlier job may have changed the mode"),
        f_mode: Known(Feed::Rate),
        plane: Known(Plane::Xy),
        tool: Known(Tool::Number(0.0)),
        nozzle: PerTool::all(Unknown("never stated")),
        flow: PerTool::all(Known(1.0)),
        block: None,
        stopped: Known(None),
    },
    State {
        numbers: [
            Unknown("never stated"), // x
            Unknown("never stated"), // y
            Unknown("never stated"), // z
            Known(0.0), // ox
            Known(0.0), // oy
            Known(0.0), // oz
            Known(0.0), // hx
            Known(0.0), // hy
            Known(0.0), // hz
            Known(1.0), // units
            Known(0.0), // e
            Unknown("never stated"), // feedrate
            Unknown("never stated"), // bed
            Unknown("never stated"), // fan
            Known(1.0), // speed
            Known(0.0), // retracted
        ],
        distance: Unknown("config.g or an earlier job may have changed the mode"),
        e_mode: Unknown("config.g or an earlier job may have changed the mode"),
        f_mode: Known(Feed::Rate),
        plane: Known(Plane::Xy),
        tool: Unknown("config.g or an earlier job may have selected a tool"),
        nozzle: PerTool::all(Unknown("never stated")),
        flow: PerTool::all(Known(1.0)),
        block: None,
        stopped: Known(None),
    },
];

pub const UNKNOWN_COMMAND: usize = 0;
pub const MACRO: usize = 1;

/// What a command does on each firmware; `None`: the firmware does not have it.
pub static ROWS: [Row; 67] = [
    // 0: unknown command
    [
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a macro of this name may exist in printer.cfg"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Units, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "firmware built from Marlin may have this command"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a macro file of this name may exist on the card"),
        ],
        run: &[
        ],
    }),
    ],
    // 1: macro
    [
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a macro may do anything"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    ],
    // 2: control flow
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Text("WORD", "abort")], Do::Stop("when WORD = abort: stop")),
            (&[Test::Text("WORD", "while")], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Units, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a loop comes back here with what its lines have changed")),
        ],
    }),
    ],
    // 3: left out
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "what a command does that is left out")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Units, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "what a command does that is left out")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Units, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "what a command does that is left out")),
        ],
    }),
    ],
    // 4: G0, G1
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("F", Compare::AtMost, 0.0)], Do::Stop("when F <= 0: stop")),
            (&[], Do::Feedrate(&[Term { of: Source::Word(Function::Same, "F"), then: &[] }])),
            (&[], Do::Move(Kind::Line)),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("F", Compare::Above, 0.0)], Do::Feedrate(&[Term { of: Source::Word(Function::Same, "F"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::Move(Kind::Line)),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Feed(Feed::Time), Test::Word("F", false)], Do::Stop("when f_mode = time and no F: stop")),
            (&[Test::Feed(Feed::Time), Test::Number("F", Compare::AtMost, 0.0)], Do::Stop("when f_mode = time and F <= 0: stop")),
            (&[Test::Feed(Feed::Rate)], Do::Feedrate(&[Term { of: Source::Word(Function::Same, "F"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
            (&[Test::Number("H", Compare::IsNot, 0.0)], Do::Lose(&[Field::X, Field::Y, Field::Z, Field::E], "H is a move of a homing file")),
            (&[Test::Number("H", Compare::Is, 1.0)], Do::Lose(&[Field::Ox, Field::Oy, Field::Oz], "an endstop tells the machine where it stands")),
            (&[Test::Word("R", true)], Do::Lose(&[Field::X, Field::Y, Field::Z], "R moves to a saved position")),
            (&[], Do::Move(Kind::Line)),
        ],
    }),
    ],
    // 5: G2, G3
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Distance(Distance::Relative)], Do::Stop("when distance = relative: stop")),
            (&[Test::Word("R", true)], Do::Stop("when R: stop")),
            (&[Test::NoCentre], Do::Stop("when no centre: stop")),
            (&[Test::Number("F", Compare::AtMost, 0.0)], Do::Stop("when F <= 0: stop")),
            (&[], Do::Feedrate(&[Term { of: Source::Word(Function::Same, "F"), then: &[] }])),
            (&[], Do::Move(Kind::Arc)),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("F", Compare::Above, 0.0)], Do::Feedrate(&[Term { of: Source::Word(Function::Same, "F"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
            (&[Test::Word("R", false), Test::NoCentre], Do::Ignore),
            (&[Test::Number("R", Compare::Is, 0.0)], Do::Ignore),
            (&[], Do::Move(Kind::Arc)),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Word("R", false), Test::NoCentre], Do::Stop("when no R and no centre: stop")),
            (&[Test::Number("R", Compare::Is, 0.0)], Do::Stop("when R = 0: stop")),
            (&[Test::Feed(Feed::Time), Test::Word("F", false)], Do::Stop("when f_mode = time and no F: stop")),
            (&[Test::Feed(Feed::Time), Test::Number("F", Compare::AtMost, 0.0)], Do::Stop("when f_mode = time and F <= 0: stop")),
            (&[Test::Feed(Feed::Rate)], Do::Feedrate(&[Term { of: Source::Word(Function::Same, "F"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::Move(Kind::Arc)),
        ],
    }),
    ],
    // 6: G10
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Retract),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Retracted, Field::Oz], "a build with FWRETRACT retracts, and M207 Z lifts the head"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[Test::Word("L", false), Test::Word("P", false), Test::Word("R", false), Test::Word("S", false)], &[Field::Oz], "M207 Z lifts the head"),
        ],
        run: &[
            (&[Test::Word("L", false), Test::Word("P", false), Test::Word("R", false), Test::Word("S", false), Test::Axis(false)], Do::Retract),
            (&[Test::Number("L", Compare::IsNot, 1.0)], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz], "a workplace gets another offset")),
            (&[Test::Number("L", Compare::IsNot, 1.0)], Do::Ignore),
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Int, "P")), active: true, otherwise: None }, &[Term { of: Source::Word(Function::Same, "S"), then: &[] }])),
            (&[Test::Axis(true)], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz], "the tool gets another offset")),
        ],
    }),
    ],
    // 7: G11
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Retract),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Retracted, Field::Oz], "a build with FWRETRACT gives the filament back, and lowers the head"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Oz], "M207 Z lifted the head"),
        ],
        run: &[
            (&[], Do::Retract),
        ],
    }),
    ],
    // 8: M101, M103
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Oz], "M207 Z lifts the head"),
        ],
        run: &[
            (&[], Do::Retract),
        ],
    }),
    ],
    // 9: G28
    [
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z], "safe_z_home and homing_override may move other axes"),
        ],
        run: &[
            (&[], Do::Home),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z], "Z may be raised, or homed at a place of its own"),
        ],
        run: &[
            (&[Test::Letter("O", true)], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz], "O homes only if an axis is not homed")),
            (&[Test::Letter("O", true)], Do::Ignore),
            (&[], Do::Home),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z], "the homing files may move other axes"),
        ],
        run: &[
            (&[], Do::Home),
        ],
    }),
    ],
    // 10: G29
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z], "probing moves the head")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::Above, 2.0)], Do::Ignore),
            (&[], Do::Forget(&[Field::Z], "the height is counted again, also when S loads or drops a map")),
            (&[Test::Number("S", Compare::Above, 0.0)], Do::Ignore),
            (&[], Do::Forget(&[Field::X, Field::Y], "probing moves the head")),
        ],
    }),
    ],
    // 11: G30, G32
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z], "probing moves the head")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Oz], "probing moves the head and sets the height")),
        ],
    }),
    ],
    // 12: G34
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Oz], "probing moves the head, and Z is homed after it")),
        ],
    }),
    None,
    ],
    // 13: BED_MESH_CALIBRATE, QUAD_GANTRY_LEVEL, Z_TILT_ADJUST, SCREWS_TILT_CALCULATE, PROBE, PROBE_CALIBRATE, PROBE_ACCURACY, DELTA_CALIBRATE, BED_SCREWS_ADJUST
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z], "probing moves the head")),
        ],
    }),
    None,
    None,
    ],
    // 14: G17, G18, G19
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Text("NAME", "G17")], Do::Mode(Mode::Plane(Plane::Xy))),
            (&[Test::Text("NAME", "G18")], Do::Mode(Mode::Plane(Plane::Xz))),
            (&[Test::Text("NAME", "G19")], Do::Mode(Mode::Plane(Plane::Yz))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Plane], "a build with CNC_WORKSPACE_PLANES selects a plane"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Text("NAME", "G17")], Do::Mode(Mode::Plane(Plane::Xy))),
            (&[Test::Text("NAME", "G18")], Do::Mode(Mode::Plane(Plane::Xz))),
            (&[Test::Text("NAME", "G19")], Do::Mode(Mode::Plane(Plane::Yz))),
        ],
    }),
    ],
    // 15: G20
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Units], "a build with INCH_MODE_SUPPORT changes to inches"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Units(25.4))),
        ],
    }),
    ],
    // 16: G21
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Units(1.0))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Units(1.0))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Units(1.0))),
        ],
    }),
    ],
    // 17: G90
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Distance(Distance::Absolute))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Distance(Distance::Absolute))),
            (&[], Do::Mode(Mode::Extrusion(Distance::Absolute))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Distance(Distance::Absolute))),
        ],
    }),
    ],
    // 18: G91
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Distance(Distance::Relative))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Distance(Distance::Relative))),
            (&[], Do::Mode(Mode::Extrusion(Distance::Relative))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Distance(Distance::Relative))),
        ],
    }),
    ],
    // 19: M82
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Extrusion(Distance::Absolute))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Extrusion(Distance::Absolute))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Extrusion(Distance::Absolute))),
        ],
    }),
    ],
    // 20: M83
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Extrusion(Distance::Relative))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Extrusion(Distance::Relative))),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Mode(Mode::Extrusion(Distance::Relative))),
        ],
    }),
    ],
    // 21: G92
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Place(0, &[Term { of: Source::Word(Function::Same, "X"), then: &[] }])),
            (&[], Do::Place(1, &[Term { of: Source::Word(Function::Same, "Y"), then: &[] }])),
            (&[], Do::Place(2, &[Term { of: Source::Word(Function::Same, "Z"), then: &[] }])),
            (&[], Do::E(&[Term { of: Source::Word(Function::Same, "E"), then: &[] }])),
            (&[Test::NoWords], Do::Place(0, &[Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::NoWords], Do::Place(1, &[Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::NoWords], Do::Place(2, &[Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::NoWords], Do::E(&[Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Place(0, &[Term { of: Source::Word(Function::Same, "X"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::Place(1, &[Term { of: Source::Word(Function::Same, "Y"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::Place(2, &[Term { of: Source::Word(Function::Same, "Z"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::E(&[Term { of: Source::Word(Function::Same, "E"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Place(0, &[Term { of: Source::Word(Function::Same, "X"), then: &[(Operator::Times, Operand::Of(Field::Units)), (Operator::Minus, Operand::Of(Field::Hx))] }])),
            (&[], Do::Place(1, &[Term { of: Source::Word(Function::Same, "Y"), then: &[(Operator::Times, Operand::Of(Field::Units)), (Operator::Minus, Operand::Of(Field::Hy))] }])),
            (&[], Do::Place(2, &[Term { of: Source::Word(Function::Same, "Z"), then: &[(Operator::Times, Operand::Of(Field::Units)), (Operator::Minus, Operand::Of(Field::Hz))] }])),
            (&[], Do::E(&[Term { of: Source::Word(Function::Same, "E"), then: &[(Operator::Times, Operand::Of(Field::Units))] }])),
        ],
    }),
    ],
    // 22: M206
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::ShiftTo(0, &[Term { of: Source::Word(Function::Same, "X"), then: &[(Operator::Times, Operand::Number(-1.0)), (Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::ShiftTo(1, &[Term { of: Source::Word(Function::Same, "Y"), then: &[(Operator::Times, Operand::Number(-1.0)), (Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::ShiftTo(2, &[Term { of: Source::Word(Function::Same, "Z"), then: &[(Operator::Times, Operand::Number(-1.0)), (Operator::Times, Operand::Of(Field::Units))] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::ShiftTo(0, &[Term { of: Source::Word(Function::Same, "X"), then: &[(Operator::Times, Operand::Number(-1.0)), (Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::ShiftTo(1, &[Term { of: Source::Word(Function::Same, "Y"), then: &[(Operator::Times, Operand::Number(-1.0)), (Operator::Times, Operand::Of(Field::Units))] }])),
            (&[], Do::ShiftTo(2, &[Term { of: Source::Word(Function::Same, "Z"), then: &[(Operator::Times, Operand::Number(-1.0)), (Operator::Times, Operand::Of(Field::Units))] }])),
        ],
    }),
    ],
    // 23: SET_GCODE_OFFSET
    [
    Some(Cell {
        whole: &["MOVE"],
        may: &[
        ],
        run: &[
            (&[], Do::ShiftBy(0, &[Term { of: Source::Word(Function::Same, "X_ADJUST"), then: &[] }])),
            (&[], Do::ShiftBy(1, &[Term { of: Source::Word(Function::Same, "Y_ADJUST"), then: &[] }])),
            (&[], Do::ShiftBy(2, &[Term { of: Source::Word(Function::Same, "Z_ADJUST"), then: &[] }])),
            (&[], Do::ShiftTo(0, &[Term { of: Source::Word(Function::Same, "X"), then: &[] }])),
            (&[], Do::ShiftTo(1, &[Term { of: Source::Word(Function::Same, "Y"), then: &[] }])),
            (&[], Do::ShiftTo(2, &[Term { of: Source::Word(Function::Same, "Z"), then: &[] }])),
            (&[Test::Word("E", true)], Do::Forget(&[Field::E], "an offset of E is not modelled")),
            (&[Test::Word("E_ADJUST", true)], Do::Forget(&[Field::E], "an offset of E is not modelled")),
            (&[Test::Number("MOVE", Compare::IsNot, 0.0)], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz], "the head moves by the offset, which is not modelled")),
        ],
    }),
    None,
    None,
    ],
    // 24: SAVE_GCODE_STATE
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    None,
    None,
    ],
    // 25: RESTORE_GCODE_STATE
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Distance, Field::EMode, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Feedrate, Field::Flow, Field::Speed, Field::Retracted], "the values that were saved are not modelled")),
        ],
    }),
    None,
    None,
    ],
    // 26: G53
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Units, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a build with CNC_COORDINATE_SYSTEMS runs the rest of the line as a command"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Lose(&[Field::X, Field::Y, Field::Z], "machine coordinates are not modelled")),
        ],
    }),
    ],
    // 27: G54, G55, G56, G57, G58, G59
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz], "a build with CNC_COORDINATE_SYSTEMS has it"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz], "the offset of a workplace")),
        ],
    }),
    ],
    // 28: G60
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    ],
    // 29: G93, G94
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Text("NAME", "G93")], Do::Mode(Mode::Feed(Feed::Time))),
            (&[Test::Text("NAME", "G94")], Do::Mode(Mode::Feed(Feed::Rate))),
        ],
    }),
    ],
    // 30: M120, M121
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Text("NAME", "M121")], Do::Forget(&[Field::Units, Field::Distance, Field::EMode, Field::Plane, Field::Feedrate], "the values that were saved are not modelled")),
            (&[Test::Text("NAME", "M121"), Test::Feed(Feed::Time)], Do::Forget(&[Field::FMode], "M121 brings back that of M120")),
        ],
    }),
    ],
    // 31: M501, M502
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Flow], "the home offset, the filament size and E as a volume are settings")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a file with settings runs")),
        ],
    }),
    ],
    // 32: SET_KINEMATIC_POSITION
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz], "the numbers of the machine change")),
        ],
    }),
    None,
    None,
    ],
    // 33: M220
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::AtMost, 0.0)], Do::Stop("when S <= 0: stop")),
            (&[], Do::Speed(&[Term { of: Source::Word(Function::Same, "S"), then: &[(Operator::Over, Operand::Number(100.0))] }, Term { of: Source::Number(1.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Letter("R", true)], Do::Forget(&[Field::Speed], "the value that M220 B saved is not modelled")),
            (&[], Do::Speed(&[Term { of: Source::Word(Function::Int, "S"), then: &[(Operator::Over, Operand::Number(100.0))] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::Below, 1.0)], Do::Ignore),
            (&[], Do::Speed(&[Term { of: Source::Word(Function::Same, "S"), then: &[(Operator::Over, Operand::Number(100.0))] }])),
        ],
    }),
    ],
    // 34: M221
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::AtMost, 0.0)], Do::Stop("when S <= 0: stop")),
            (&[], Do::Flow(Tools::One { named: None, active: true, otherwise: None }, &[Term { of: Source::Word(Function::Same, "S"), then: &[(Operator::Over, Operand::Number(100.0))] }, Term { of: Source::Number(1.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Flow(Tools::One { named: Some(Source::Word(Function::Byte, "T")), active: true, otherwise: None }, &[Term { of: Source::Word(Function::Int, "S"), then: &[(Operator::Over, Operand::Number(100.0))] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::Below, 1.0)], Do::Ignore),
            (&[Test::Word("D", true)], Do::Forget(&[Field::Flow], "D is an extruder, not a tool")),
            (&[Test::Word("D", false)], Do::Flow(Tools::One { named: None, active: true, otherwise: None }, &[Term { of: Source::Word(Function::Same, "S"), then: &[(Operator::Over, Operand::Number(100.0))] }])),
        ],
    }),
    ],
    // 35: M200
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::Is, 0.0)], Do::Ignore),
            (&[Test::Number("D", Compare::Above, 0.0)], Do::Forget(&[Field::Flow], "E is a volume")),
            (&[Test::Letter("S", true)], Do::Forget(&[Field::Flow], "E is a volume, also with S alone")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::Is, 0.0)], Do::Ignore),
            (&[Test::Number("D", Compare::Above, 0.0)], Do::Forget(&[Field::Flow], "E is a volume")),
            (&[Test::Number("S", Compare::Above, 0.0)], Do::Forget(&[Field::Flow], "E is a volume")),
        ],
    }),
    ],
    // 36: M104
    [
    Some(Cell {
        whole: &["T"],
        may: &[
        ],
        run: &[
            (&[Test::Number("T", Compare::Below, 0.0)], Do::Stop("when T < 0: stop")),
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Same, "T")), active: true, otherwise: None }, &[Term { of: Source::Word(Function::Same, "S"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Word("I", true)], Do::Forget(&[Field::Nozzle], "a preset of the firmware")),
            (&[Test::Word("I", true)], Do::Ignore),
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Byte, "T")), active: true, otherwise: None }, &[Term { of: Source::Word(Function::Int, "S"), then: &[] }])),
            (&[Test::Number("F", Compare::IsNot, 0.0)], Do::Forget(&[Field::Nozzle], "AUTOTEMP changes the target with the speed")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Int, "T")), active: true, otherwise: Some(0.0) }, &[Term { of: Source::Word(Function::Same, "R"), then: &[] }, Term { of: Source::Word(Function::Same, "S"), then: &[] }])),
        ],
    }),
    ],
    // 37: M109
    [
    Some(Cell {
        whole: &["T"],
        may: &[
        ],
        run: &[
            (&[Test::Number("T", Compare::Below, 0.0)], Do::Stop("when T < 0: stop")),
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Same, "T")), active: true, otherwise: None }, &[Term { of: Source::Word(Function::Same, "S"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Word("I", true)], Do::Forget(&[Field::Nozzle], "a preset of the firmware")),
            (&[Test::Word("I", true)], Do::Ignore),
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Byte, "T")), active: true, otherwise: None }, &[Term { of: Source::Word(Function::Int, "S"), then: &[] }, Term { of: Source::Word(Function::Int, "R"), then: &[] }])),
            (&[Test::Number("F", Compare::IsNot, 0.0)], Do::Forget(&[Field::Nozzle], "AUTOTEMP changes the target with the speed")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[Test::NoTool, Test::Word("R", true)], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::E, Field::Nozzle, Field::Fan, Field::Retracted], "it selects a tool, with the tool change files"),
            (&[Test::NoTool, Test::Word("S", true)], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::E, Field::Nozzle, Field::Fan, Field::Retracted], "it selects a tool, with the tool change files"),
        ],
        run: &[
            (&[Test::Number("T", Compare::Below, 0.0)], Do::Ignore),
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Int, "T")), active: true, otherwise: Some(0.0) }, &[Term { of: Source::Word(Function::Same, "R"), then: &[] }, Term { of: Source::Word(Function::Same, "S"), then: &[] }])),
            (&[Test::NoTool, Test::Word("R", true)], Do::Tool(&[Term { of: Source::Word(Function::Int, "T"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::NoTool, Test::Word("S", true)], Do::Tool(&[Term { of: Source::Word(Function::Int, "T"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    ],
    // 38: M140
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Bed(&[Term { of: Source::Word(Function::Same, "S"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Word("I", true)], Do::Forget(&[Field::Bed], "a preset of the firmware")),
            (&[Test::Word("I", true)], Do::Ignore),
            (&[], Do::Bed(&[Term { of: Source::Word(Function::Int, "S"), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("P", Compare::Above, 0.0)], Do::Ignore),
            (&[Test::Number("S", Compare::AtMost, -273.0)], Do::Bed(&[Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::Number("S", Compare::Above, -273.0)], Do::Bed(&[Term { of: Source::Word(Function::Same, "S"), then: &[] }])),
        ],
    }),
    ],
    // 39: M190
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Bed(&[Term { of: Source::Word(Function::Same, "S"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Word("I", true)], Do::Forget(&[Field::Bed], "a preset of the firmware")),
            (&[Test::Word("I", true)], Do::Ignore),
            (&[], Do::Bed(&[Term { of: Source::Word(Function::Int, "S"), then: &[] }, Term { of: Source::Word(Function::Int, "R"), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("P", Compare::Above, 0.0)], Do::Ignore),
            (&[], Do::Bed(&[Term { of: Source::Word(Function::Same, "R"), then: &[] }, Term { of: Source::Word(Function::Same, "S"), then: &[] }])),
        ],
    }),
    ],
    // 40: M106
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("S", Compare::Below, 0.0)], Do::Stop("when S < 0: stop")),
            (&[], Do::Fan(&[Term { of: Source::Word(Function::ShareOf255, "S"), then: &[] }, Term { of: Source::Number(1.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[Test::Number("T", Compare::Above, 0.0)], &[Field::Fan], "a build with EXTRA_FAN_SPEED has a second speed"),
        ],
        run: &[
            (&[Test::Number("P", Compare::Above, 0.0)], Do::Ignore),
            (&[Test::Word("I", true)], Do::Forget(&[Field::Fan], "a preset of the firmware")),
            (&[Test::Word("I", true)], Do::Ignore),
            (&[Test::Letter("A", true), Test::Word("S", false)], Do::Ignore),
            (&[], Do::Fan(&[Term { of: Source::Word(Function::IntShareOf255, "S"), then: &[] }, Term { of: Source::Number(1.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("P", Compare::Above, 0.0)], Do::Ignore),
            (&[], Do::Fan(&[Term { of: Source::Word(Function::ShareOr255, "S"), then: &[] }])),
            (&[Test::Word("R", true), Test::Word("P", false)], Do::Forget(&[Field::Fan], "a saved value")),
        ],
    }),
    ],
    // 41: M107
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Fan(&[Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Number("P", Compare::Above, 0.0)], Do::Ignore),
            (&[], Do::Fan(&[Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Fan(&[Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    ],
    // 42: M42
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
            (&[Test::Word("S", true)], &[Field::Fan], "the pin may be the fan's"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    ],
    // 43: M568
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Nozzle(Tools::One { named: Some(Source::Word(Function::Int, "P")), active: true, otherwise: None }, &[Term { of: Source::Word(Function::Same, "S"), then: &[] }])),
            (&[Test::Word("A", true)], Do::Forget(&[Field::Nozzle], "A turns the heaters of a tool off or to standby")),
        ],
    }),
    ],
    // 44: M144
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::Bed], "the standby temperature is not modelled")),
        ],
    }),
    ],
    // 45: TURN_OFF_HEATERS
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Nozzle(Tools::Every, &[Term { of: Source::Number(0.0), then: &[] }])),
            (&[], Do::Bed(&[Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    None,
    None,
    ],
    // 46: SET_HEATER_TEMPERATURE
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Letter("HEATER", false)], Do::Stop("when no HEATER: stop")),
            (&[Test::Text("HEATER", "heater_bed")], Do::Bed(&[Term { of: Source::Word(Function::Same, "TARGET"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::Text("HEATER", "extruder")], Do::Nozzle(Tools::One { named: Some(Source::Number(0.0)), active: false, otherwise: None }, &[Term { of: Source::Word(Function::Same, "TARGET"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::Text("HEATER", "extruder1")], Do::Nozzle(Tools::One { named: Some(Source::Number(1.0)), active: false, otherwise: None }, &[Term { of: Source::Word(Function::Same, "TARGET"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::Text("HEATER", "extruder2")], Do::Nozzle(Tools::One { named: Some(Source::Number(2.0)), active: false, otherwise: None }, &[Term { of: Source::Word(Function::Same, "TARGET"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
            (&[Test::Text("HEATER", "extruder3")], Do::Nozzle(Tools::One { named: Some(Source::Number(3.0)), active: false, otherwise: None }, &[Term { of: Source::Word(Function::Same, "TARGET"), then: &[] }, Term { of: Source::Number(0.0), then: &[] }])),
        ],
    }),
    None,
    None,
    ],
    // 47: M404
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Flow], "a build with FILAMENT_WIDTH_SENSOR changes the flow with the width"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    ],
    // 48: M405, M406
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Flow], "a build with FILAMENT_WIDTH_SENSOR changes the flow with the width"),
        ],
        run: &[
        ],
    }),
    None,
    ],
    // 49: ENABLE_FILAMENT_WIDTH_SENSOR, DISABLE_FILAMENT_WIDTH_SENSOR
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::Flow], "the sensor sets the flow with M221")),
        ],
    }),
    None,
    None,
    ],
    // 50: T
    [
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "Klipper has no T command, so it is a macro or unknown"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[Test::ToolChanges], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::E, Field::Feedrate, Field::Retracted, Field::Fan, Field::Nozzle], "parking, a tool offset, a filament swap and a standby temperature are options of the build"),
        ],
        run: &[
            (&[Test::Word("#", false)], Do::Ignore),
            (&[], Do::Tool(&[Term { of: Source::Word(Function::Same, "#"), then: &[] }])),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
            (&[Test::ToolChanges], &[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::E, Field::Nozzle, Field::Fan, Field::Retracted], "the tool change files and a tool offset"),
        ],
        run: &[
            (&[Test::Word("#", false), Test::Word("R", false)], Do::Ignore),
            (&[Test::Number("#", Compare::Below, 0.0)], Do::NoTool),
            (&[Test::Number("#", Compare::AtLeast, 0.0)], Do::Tool(&[Term { of: Source::Word(Function::Same, "#"), then: &[] }])),
            (&[Test::Word("#", false)], Do::Forget(&[Field::Tool], "R selects the tool of a saved position")),
        ],
    }),
    ],
    // 51: ACTIVATE_EXTRUDER
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Letter("EXTRUDER", false)], Do::Stop("when no EXTRUDER: stop")),
            (&[Test::ToolChanges], Do::Flow(Tools::One { named: None, active: true, otherwise: None }, &[Term { of: Source::Number(1.0), then: &[] }])),
            (&[Test::ToolChanges], Do::E(&[Term { of: Source::Number(0.0), then: &[] }])),
            (&[], Do::Tool(&[Term { of: Source::ToolIndex("EXTRUDER"), then: &[] }])),
        ],
    }),
    None,
    None,
    ],
    // 52: M0, M1
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    ],
    // 53: M2
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    ],
    // 54: M112
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    ],
    // 55: M98
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a macro file may do anything")),
        ],
    }),
    ],
    // 56: M600
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::E, Field::Retracted], "a filament change moves the head and the filament")),
            (&[Test::Word("R", true)], Do::Forget(&[Field::Nozzle], "a target for after the change")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a pause runs pause.g or filament-change.g and then resume.g, which may do anything")),
        ],
    }),
    ],
    // 57: M226
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a pause runs pause.g or filament-change.g and then resume.g, which may do anything")),
        ],
    }),
    ],
    // 58: M601
    [
    None,
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a pause runs pause.g or filament-change.g and then resume.g, which may do anything")),
        ],
    }),
    ],
    // 59: M25
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::E, Field::Retracted], "a pause may park the head")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a pause runs pause.g or filament-change.g and then resume.g, which may do anything")),
        ],
    }),
    ],
    // 60: M125
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::E, Field::Retracted], "a pause parks the head")),
        ],
    }),
    None,
    ],
    // 61: M701, M702
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::E, Field::Retracted], "the filament and maybe Z move")),
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::E, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "a macro file may do anything")),
        ],
    }),
    ],
    // 62: PAUSE, RESUME
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z, Field::Ox, Field::Oy, Field::Oz, Field::Hx, Field::Hy, Field::Hz, Field::Distance, Field::EMode, Field::E, Field::Feedrate, Field::Plane, Field::Nozzle, Field::Bed, Field::Fan, Field::Flow, Field::Speed, Field::Tool, Field::Retracted], "the pause is up to the user and mostly to a macro")),
        ],
    }),
    None,
    None,
    ],
    // 63: CANCEL_PRINT, RESTART, FIRMWARE_RESTART
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Stop("stop")),
        ],
    }),
    None,
    None,
    ],
    // 64: M290
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
            (&[], &[Field::Ox, Field::Oy, Field::Oz, Field::Hz], "a build with BABYSTEPPING moves the head, and may keep it for the next homing"),
        ],
        run: &[
        ],
    }),
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[Test::Word("X", true)], Do::Forget(&[Field::Ox, Field::Hx], "a babystep")),
            (&[Test::Word("Y", true)], Do::Forget(&[Field::Oy, Field::Hy], "a babystep")),
            (&[Test::Word("Z", true)], Do::Forget(&[Field::Oz, Field::Hz], "a babystep")),
            (&[Test::Word("S", true)], Do::Forget(&[Field::Oz, Field::Hz], "a babystep")),
        ],
    }),
    ],
    // 65: M420
    [
    None,
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::Z], "the height is counted again with or without the mesh")),
        ],
    }),
    None,
    ],
    // 66: BED_MESH_CLEAR, BED_MESH_PROFILE, BED_MESH_OFFSET, SET_SKEW, SKEW_PROFILE, SET_Z_THERMAL_ADJUST
    [
    Some(Cell {
        whole: &[],
        may: &[
        ],
        run: &[
            (&[], Do::Forget(&[Field::X, Field::Y, Field::Z], "the place is counted again with another correction")),
        ],
    }),
    None,
    None,
    ],
];

/// Every command of the table by name, sorted.
pub static NAMES: [(&str, Entry); 554] = [
    ("ABORT", Entry::Row(3)),
    ("ACCELEROMETER_DEBUG_READ", Entry::Row(3)),
    ("ACCELEROMETER_DEBUG_WRITE", Entry::Row(3)),
    ("ACCELEROMETER_MEASURE", Entry::Row(3)),
    ("ACCELEROMETER_QUERY", Entry::Row(3)),
    ("ACCEPT", Entry::Row(3)),
    ("ACTIVATE_EXTRUDER", Entry::Row(51)),
    ("ADJUSTED", Entry::Row(3)),
    ("ANGLE_CALIBRATE", Entry::Row(3)),
    ("ANGLE_CHIP_CALIBRATE", Entry::Row(3)),
    ("ANGLE_DEBUG_READ", Entry::Row(3)),
    ("ANGLE_DEBUG_WRITE", Entry::Row(3)),
    ("AXIS_TWIST_COMPENSATION_CALIBRATE", Entry::Row(3)),
    ("BED_MESH_CALIBRATE", Entry::Row(13)),
    ("BED_MESH_CLEAR", Entry::Row(66)),
    ("BED_MESH_MAP", Entry::Row(3)),
    ("BED_MESH_OFFSET", Entry::Row(66)),
    ("BED_MESH_OUTPUT", Entry::Row(3)),
    ("BED_MESH_PROFILE", Entry::Row(66)),
    ("BED_SCREWS_ADJUST", Entry::Row(13)),
    ("BED_TILT_CALIBRATE", Entry::Row(3)),
    ("BLTOUCH_DEBUG", Entry::Row(3)),
    ("BLTOUCH_STORE", Entry::Row(3)),
    ("CALC_MEASURED_SKEW", Entry::Row(3)),
    ("CALIBRATE", Entry::Row(3)),
    ("CANCEL_PRINT", Entry::Row(63)),
    ("CLEAR_PAUSE", Entry::Neutral([true, false, false])),
    ("DELTA_ANALYZE", Entry::Row(3)),
    ("DELTA_CALIBRATE", Entry::Row(13)),
    ("DISABLE_FILAMENT_WIDTH_LOG", Entry::Neutral([true, false, false])),
    ("DISABLE_FILAMENT_WIDTH_SENSOR", Entry::Row(49)),
    ("DUMP_TMC", Entry::Neutral([true, false, false])),
    ("ECHO", Entry::Neutral([true, false, false])),
    ("ENABLE_FILAMENT_WIDTH_LOG", Entry::Neutral([true, false, false])),
    ("ENABLE_FILAMENT_WIDTH_SENSOR", Entry::Row(49)),
    ("ENDSTOP_PHASE_CALIBRATE", Entry::Row(3)),
    ("EXCLUDE_OBJECT", Entry::Row(3)),
    ("EXCLUDE_OBJECT_DEFINE", Entry::Neutral([true, false, false])),
    ("EXCLUDE_OBJECT_END", Entry::Neutral([true, false, false])),
    ("EXCLUDE_OBJECT_START", Entry::Neutral([true, false, false])),
    ("FIRMWARE_RESTART", Entry::Row(63)),
    ("FORCE_MOVE", Entry::Row(3)),
    ("G0", Entry::Row(4)),
    ("G1", Entry::Row(4)),
    ("G10", Entry::Row(6)),
    ("G11", Entry::Row(7)),
    ("G12", Entry::Row(3)),
    ("G130", Entry::Row(3)),
    ("G161", Entry::Row(3)),
    ("G162", Entry::Row(3)),
    ("G17", Entry::Row(14)),
    ("G18", Entry::Row(14)),
    ("G19", Entry::Row(14)),
    ("G2", Entry::Row(5)),
    ("G20", Entry::Row(15)),
    ("G21", Entry::Row(16)),
    ("G23", Entry::Row(3)),
    ("G26", Entry::Row(3)),
    ("G27", Entry::Row(3)),
    ("G28", Entry::Row(9)),
    ("G28.14", Entry::Row(3)),
    ("G29", Entry::Row(10)),
    ("G3", Entry::Row(5)),
    ("G30", Entry::Row(11)),
    ("G31", Entry::Row(3)),
    ("G32", Entry::Row(11)),
    ("G33", Entry::Row(3)),
    ("G34", Entry::Row(12)),
    ("G35", Entry::Row(3)),
    ("G38", Entry::Row(3)),
    ("G4", Entry::Neutral([true, true, true])),
    ("G42", Entry::Row(3)),
    ("G425", Entry::Row(3)),
    ("G5", Entry::Row(3)),
    ("G53", Entry::Row(26)),
    ("G54", Entry::Row(27)),
    ("G55", Entry::Row(27)),
    ("G56", Entry::Row(27)),
    ("G57", Entry::Row(27)),
    ("G58", Entry::Row(27)),
    ("G59", Entry::Row(27)),
    ("G6", Entry::Row(3)),
    ("G60", Entry::Row(28)),
    ("G61", Entry::Row(3)),
    ("G64", Entry::Row(3)),
    ("G68", Entry::Row(3)),
    ("G69", Entry::Row(3)),
    ("G76", Entry::Row(3)),
    ("G80", Entry::Neutral([false, true, false])),
    ("G800", Entry::Row(3)),
    ("G90", Entry::Row(17)),
    ("G91", Entry::Row(18)),
    ("G92", Entry::Row(21)),
    ("G93", Entry::Row(29)),
    ("G94", Entry::Row(29)),
    ("GET_CURRENT_SKEW", Entry::Row(3)),
    ("GET_POSITION", Entry::Neutral([true, false, false])),
    ("GET_RETRACTION", Entry::Neutral([true, false, false])),
    ("HELP", Entry::Neutral([true, false, false])),
    ("INIT_TMC", Entry::Neutral([true, false, false])),
    ("LDC_CALIBRATE_DRIVE_CURRENT", Entry::Row(3)),
    ("LOAD_CELL_CALIBRATE", Entry::Row(3)),
    ("LOAD_CELL_DIAGNOSTIC", Entry::Row(3)),
    ("LOAD_CELL_READ", Entry::Row(3)),
    ("LOAD_CELL_TARE", Entry::Row(3)),
    ("LOAD_CELL_TEST_TAP", Entry::Row(3)),
    ("M0", Entry::Row(52)),
    ("M1", Entry::Row(52)),
    ("M10", Entry::Row(3)),
    ("M100", Entry::Row(3)),
    ("M1000", Entry::Row(3)),
    ("M1001", Entry::Row(3)),
    ("M101", Entry::Row(8)),
    ("M102", Entry::Neutral([false, true, true])),
    ("M103", Entry::Row(8)),
    ("M104", Entry::Row(36)),
    ("M105", Entry::Neutral([true, true, true])),
    ("M106", Entry::Row(40)),
    ("M107", Entry::Row(41)),
    ("M108", Entry::Neutral([false, true, true])),
    ("M109", Entry::Row(37)),
    ("M11", Entry::Row(3)),
    ("M110", Entry::Neutral([true, true, true])),
    ("M111", Entry::Row(3)),
    ("M112", Entry::Row(54)),
    ("M113", Entry::Neutral([false, true, false])),
    ("M114", Entry::Neutral([true, true, true])),
    ("M115", Entry::Neutral([true, true, true])),
    ("M116", Entry::Neutral([false, false, true])),
    ("M117", Entry::Neutral([true, true, true])),
    ("M118", Entry::Neutral([true, true, true])),
    ("M119", Entry::Neutral([true, true, true])),
    ("M12", Entry::Row(3)),
    ("M120", Entry::Row(30)),
    ("M121", Entry::Row(30)),
    ("M122", Entry::Neutral([false, true, true])),
    ("M123", Entry::Neutral([false, true, false])),
    ("M125", Entry::Row(60)),
    ("M126", Entry::Row(3)),
    ("M127", Entry::Row(3)),
    ("M128", Entry::Row(3)),
    ("M129", Entry::Row(3)),
    ("M140", Entry::Row(38)),
    ("M141", Entry::Neutral([false, true, true])),
    ("M143", Entry::Neutral([false, true, true])),
    ("M144", Entry::Row(44)),
    ("M145", Entry::Neutral([false, true, false])),
    ("M149", Entry::Row(3)),
    ("M150", Entry::Neutral([false, true, true])),
    ("M154", Entry::Neutral([false, true, false])),
    ("M155", Entry::Neutral([false, true, false])),
    ("M16", Entry::Row(3)),
    ("M163", Entry::Row(3)),
    ("M164", Entry::Row(3)),
    ("M165", Entry::Row(3)),
    ("M166", Entry::Row(3)),
    ("M17", Entry::Neutral([false, true, true])),
    ("M18", Entry::Neutral([true, true, true])),
    ("M190", Entry::Row(39)),
    ("M191", Entry::Neutral([false, true, true])),
    ("M192", Entry::Row(3)),
    ("M193", Entry::Row(3)),
    ("M2", Entry::Row(53)),
    ("M20", Entry::Neutral([true, true, true])),
    ("M200", Entry::Row(35)),
    ("M201", Entry::Neutral([false, true, true])),
    ("M202", Entry::Row(3)),
    ("M203", Entry::Neutral([false, true, true])),
    ("M204", Entry::Neutral([true, true, true])),
    ("M205", Entry::Neutral([false, true, true])),
    ("M206", Entry::Row(22)),
    ("M207", Entry::Neutral([false, true, true])),
    ("M208", Entry::Neutral([false, true, true])),
    ("M209", Entry::Row(3)),
    ("M21", Entry::Neutral([true, true, true])),
    ("M211", Entry::Neutral([false, true, false])),
    ("M217", Entry::Row(3)),
    ("M218", Entry::Row(3)),
    ("M22", Entry::Neutral([false, true, true])),
    ("M220", Entry::Row(33)),
    ("M221", Entry::Row(34)),
    ("M226", Entry::Row(57)),
    ("M23", Entry::Row(3)),
    ("M24", Entry::Row(3)),
    ("M240", Entry::Neutral([false, true, false])),
    ("M25", Entry::Row(59)),
    ("M250", Entry::Neutral([false, true, false])),
    ("M255", Entry::Neutral([false, true, false])),
    ("M256", Entry::Neutral([false, true, false])),
    ("M26", Entry::Row(3)),
    ("M260", Entry::Row(3)),
    ("M261", Entry::Row(3)),
    ("M27", Entry::Neutral([true, true, true])),
    ("M28", Entry::Row(3)),
    ("M280", Entry::Neutral([false, true, true])),
    ("M281", Entry::Row(3)),
    ("M282", Entry::Row(3)),
    ("M29", Entry::Row(3)),
    ("M290", Entry::Row(64)),
    ("M291", Entry::Row(3)),
    ("M292", Entry::Row(3)),
    ("M3", Entry::Row(3)),
    ("M30", Entry::Row(3)),
    ("M300", Entry::Neutral([false, true, true])),
    ("M301", Entry::Neutral([false, true, true])),
    ("M302", Entry::Neutral([false, true, true])),
    ("M303", Entry::Row(3)),
    ("M304", Entry::Neutral([false, true, true])),
    ("M305", Entry::Neutral([false, true, true])),
    ("M306", Entry::Row(3)),
    ("M307", Entry::Neutral([false, false, true])),
    ("M308", Entry::Neutral([false, false, true])),
    ("M309", Entry::Neutral([false, true, true])),
    ("M31", Entry::Neutral([false, true, false])),
    ("M32", Entry::Row(3)),
    ("M33", Entry::Row(3)),
    ("M34", Entry::Row(3)),
    ("M3426", Entry::Row(3)),
    ("M350", Entry::Neutral([false, true, true])),
    ("M351", Entry::Row(3)),
    ("M355", Entry::Neutral([false, true, false])),
    ("M36", Entry::Row(3)),
    ("M360", Entry::Row(3)),
    ("M361", Entry::Row(3)),
    ("M362", Entry::Row(3)),
    ("M363", Entry::Row(3)),
    ("M364", Entry::Row(3)),
    ("M37", Entry::Row(3)),
    ("M374", Entry::Row(3)),
    ("M375", Entry::Row(3)),
    ("M376", Entry::Row(3)),
    ("M38", Entry::Row(3)),
    ("M380", Entry::Row(3)),
    ("M381", Entry::Row(3)),
    ("M39", Entry::Row(3)),
    ("M4", Entry::Row(3)),
    ("M400", Entry::Neutral([true, true, true])),
    ("M401", Entry::Row(3)),
    ("M402", Entry::Row(3)),
    ("M403", Entry::Row(3)),
    ("M404", Entry::Row(47)),
    ("M405", Entry::Row(48)),
    ("M406", Entry::Row(48)),
    ("M407", Entry::Neutral([false, true, true])),
    ("M408", Entry::Neutral([false, false, true])),
    ("M409", Entry::Neutral([false, false, true])),
    ("M410", Entry::Row(3)),
    ("M412", Entry::Neutral([false, true, false])),
    ("M413", Entry::Neutral([false, true, false])),
    ("M414", Entry::Neutral([false, true, false])),
    ("M42", Entry::Row(42)),
    ("M420", Entry::Row(65)),
    ("M421", Entry::Row(3)),
    ("M422", Entry::Row(3)),
    ("M423", Entry::Row(3)),
    ("M425", Entry::Row(3)),
    ("M428", Entry::Row(3)),
    ("M43", Entry::Row(3)),
    ("M430", Entry::Row(3)),
    ("M450", Entry::Row(3)),
    ("M451", Entry::Row(3)),
    ("M452", Entry::Row(3)),
    ("M453", Entry::Row(3)),
    ("M470", Entry::Row(3)),
    ("M471", Entry::Row(3)),
    ("M472", Entry::Row(3)),
    ("M48", Entry::Row(3)),
    ("M486", Entry::Neutral([false, true, true])),
    ("M5", Entry::Row(3)),
    ("M500", Entry::Neutral([false, true, true])),
    ("M501", Entry::Row(31)),
    ("M502", Entry::Row(31)),
    ("M503", Entry::Neutral([false, true, true])),
    ("M504", Entry::Neutral([false, true, false])),
    ("M505", Entry::Row(3)),
    ("M510", Entry::Row(3)),
    ("M511", Entry::Row(3)),
    ("M512", Entry::Row(3)),
    ("M524", Entry::Row(3)),
    ("M540", Entry::Row(3)),
    ("M550", Entry::Row(3)),
    ("M551", Entry::Row(3)),
    ("M552", Entry::Row(3)),
    ("M553", Entry::Row(3)),
    ("M554", Entry::Row(3)),
    ("M555", Entry::Neutral([false, false, true])),
    ("M556", Entry::Row(3)),
    ("M557", Entry::Neutral([false, false, true])),
    ("M558", Entry::Neutral([false, false, true])),
    ("M559", Entry::Row(3)),
    ("M560", Entry::Row(3)),
    ("M561", Entry::Row(3)),
    ("M562", Entry::Row(3)),
    ("M563", Entry::Row(3)),
    ("M564", Entry::Neutral([false, false, true])),
    ("M566", Entry::Neutral([false, false, true])),
    ("M567", Entry::Row(3)),
    ("M568", Entry::Row(43)),
    ("M569", Entry::Neutral([false, true, true])),
    ("M570", Entry::Neutral([false, false, true])),
    ("M571", Entry::Row(3)),
    ("M572", Entry::Neutral([false, false, true])),
    ("M574", Entry::Neutral([false, false, true])),
    ("M575", Entry::Row(3)),
    ("M576", Entry::Row(3)),
    ("M577", Entry::Row(3)),
    ("M579", Entry::Row(3)),
    ("M581", Entry::Row(3)),
    ("M582", Entry::Row(3)),
    ("M584", Entry::Row(3)),
    ("M585", Entry::Row(3)),
    ("M586", Entry::Row(3)),
    ("M587", Entry::Row(3)),
    ("M588", Entry::Row(3)),
    ("M589", Entry::Row(3)),
    ("M591", Entry::Neutral([false, false, true])),
    ("M592", Entry::Neutral([false, false, true])),
    ("M593", Entry::Neutral([false, true, true])),
    ("M594", Entry::Row(3)),
    ("M595", Entry::Row(3)),
    ("M596", Entry::Row(3)),
    ("M597", Entry::Row(3)),
    ("M598", Entry::Row(3)),
    ("M599", Entry::Row(3)),
    ("M600", Entry::Row(56)),
    ("M601", Entry::Row(58)),
    ("M603", Entry::Neutral([false, true, false])),
    ("M605", Entry::Row(3)),
    ("M606", Entry::Row(3)),
    ("M665", Entry::Row(3)),
    ("M666", Entry::Row(3)),
    ("M667", Entry::Row(3)),
    ("M669", Entry::Row(3)),
    ("M670", Entry::Row(3)),
    ("M671", Entry::Row(3)),
    ("M672", Entry::Row(3)),
    ("M673", Entry::Row(3)),
    ("M674", Entry::Row(3)),
    ("M675", Entry::Row(3)),
    ("M7", Entry::Row(3)),
    ("M701", Entry::Row(61)),
    ("M702", Entry::Row(61)),
    ("M703", Entry::Row(3)),
    ("M710", Entry::Neutral([false, true, false])),
    ("M7219", Entry::Row(3)),
    ("M73", Entry::Neutral([true, true, true])),
    ("M75", Entry::Neutral([false, true, false])),
    ("M750", Entry::Row(3)),
    ("M751", Entry::Row(3)),
    ("M752", Entry::Row(3)),
    ("M753", Entry::Row(3)),
    ("M754", Entry::Row(3)),
    ("M755", Entry::Row(3)),
    ("M756", Entry::Row(3)),
    ("M76", Entry::Neutral([false, true, false])),
    ("M77", Entry::Neutral([false, true, false])),
    ("M78", Entry::Neutral([false, true, false])),
    ("M8", Entry::Row(3)),
    ("M80", Entry::Neutral([false, true, true])),
    ("M800", Entry::Row(3)),
    ("M808", Entry::Row(3)),
    ("M81", Entry::Row(3)),
    ("M810", Entry::Row(3)),
    ("M811", Entry::Row(3)),
    ("M812", Entry::Row(3)),
    ("M813", Entry::Row(3)),
    ("M814", Entry::Row(3)),
    ("M815", Entry::Row(3)),
    ("M816", Entry::Row(3)),
    ("M817", Entry::Row(3)),
    ("M818", Entry::Row(3)),
    ("M819", Entry::Row(3)),
    ("M82", Entry::Row(19)),
    ("M83", Entry::Row(20)),
    ("M84", Entry::Neutral([true, true, true])),
    ("M85", Entry::Neutral([false, true, true])),
    ("M851", Entry::Row(3)),
    ("M852", Entry::Row(3)),
    ("M860", Entry::Row(3)),
    ("M861", Entry::Row(3)),
    ("M862", Entry::Row(3)),
    ("M863", Entry::Row(3)),
    ("M864", Entry::Row(3)),
    ("M865", Entry::Row(3)),
    ("M866", Entry::Row(3)),
    ("M867", Entry::Row(3)),
    ("M868", Entry::Row(3)),
    ("M869", Entry::Row(3)),
    ("M871", Entry::Row(3)),
    ("M876", Entry::Row(3)),
    ("M9", Entry::Row(3)),
    ("M900", Entry::Neutral([false, true, false])),
    ("M905", Entry::Row(3)),
    ("M906", Entry::Neutral([false, true, true])),
    ("M907", Entry::Neutral([false, true, false])),
    ("M908", Entry::Row(3)),
    ("M909", Entry::Row(3)),
    ("M910", Entry::Row(3)),
    ("M911", Entry::Neutral([false, true, true])),
    ("M912", Entry::Row(3)),
    ("M913", Entry::Neutral([false, true, true])),
    ("M914", Entry::Neutral([false, true, false])),
    ("M915", Entry::Neutral([false, false, true])),
    ("M916", Entry::Row(3)),
    ("M917", Entry::Neutral([false, false, true])),
    ("M918", Entry::Row(3)),
    ("M919", Entry::Row(3)),
    ("M92", Entry::Row(3)),
    ("M928", Entry::Row(3)),
    ("M929", Entry::Row(3)),
    ("M950", Entry::Row(3)),
    ("M951", Entry::Row(3)),
    ("M952", Entry::Row(3)),
    ("M953", Entry::Row(3)),
    ("M954", Entry::Row(3)),
    ("M955", Entry::Row(3)),
    ("M956", Entry::Row(3)),
    ("M957", Entry::Row(3)),
    ("M98", Entry::Row(55)),
    ("M99", Entry::Row(3)),
    ("M993", Entry::Row(3)),
    ("M994", Entry::Row(3)),
    ("M995", Entry::Row(3)),
    ("M997", Entry::Row(3)),
    ("M998", Entry::Row(3)),
    ("M999", Entry::Row(3)),
    ("MANUAL_PROBE", Entry::Row(3)),
    ("MANUAL_STEPPER", Entry::Row(3)),
    ("MEASURE_AXES_NOISE", Entry::Row(3)),
    ("NEXT", Entry::Row(3)),
    ("O0", Entry::Row(3)),
    ("O1", Entry::Row(3)),
    ("O10", Entry::Row(3)),
    ("O11", Entry::Row(3)),
    ("O12", Entry::Row(3)),
    ("O13", Entry::Row(3)),
    ("O14", Entry::Row(3)),
    ("O15", Entry::Row(3)),
    ("O16", Entry::Row(3)),
    ("O17", Entry::Row(3)),
    ("O18", Entry::Row(3)),
    ("O19", Entry::Row(3)),
    ("O2", Entry::Row(3)),
    ("O20", Entry::Row(3)),
    ("O21", Entry::Row(3)),
    ("O22", Entry::Row(3)),
    ("O23", Entry::Row(3)),
    ("O24", Entry::Row(3)),
    ("O25", Entry::Row(3)),
    ("O26", Entry::Row(3)),
    ("O27", Entry::Row(3)),
    ("O28", Entry::Row(3)),
    ("O29", Entry::Row(3)),
    ("O3", Entry::Row(3)),
    ("O30", Entry::Row(3)),
    ("O31", Entry::Row(3)),
    ("O32", Entry::Row(3)),
    ("O4", Entry::Row(3)),
    ("O5", Entry::Row(3)),
    ("O6", Entry::Row(3)),
    ("O7", Entry::Row(3)),
    ("O8", Entry::Row(3)),
    ("O9", Entry::Row(3)),
    ("PALETTE_CLEAR", Entry::Row(3)),
    ("PALETTE_CONNECT", Entry::Row(3)),
    ("PALETTE_CUT", Entry::Row(3)),
    ("PALETTE_DISCONNECT", Entry::Row(3)),
    ("PALETTE_SMART_LOAD", Entry::Row(3)),
    ("PAUSE", Entry::Row(62)),
    ("PID_CALIBRATE", Entry::Row(3)),
    ("PROBE", Entry::Row(13)),
    ("PROBE_ACCURACY", Entry::Row(13)),
    ("PROBE_CALIBRATE", Entry::Row(13)),
    ("PROBE_EDDY_CURRENT_CALIBRATE", Entry::Row(3)),
    ("PROBE_EDDY_CURRENT_TAP_CALIBRATE", Entry::Row(3)),
    ("QUAD_GANTRY_LEVEL", Entry::Row(13)),
    ("QUERY_ADC", Entry::Neutral([true, false, false])),
    ("QUERY_BUTTON", Entry::Neutral([true, false, false])),
    ("QUERY_ENDSTOPS", Entry::Neutral([true, false, false])),
    ("QUERY_FILAMENT_SENSOR", Entry::Neutral([true, false, false])),
    ("QUERY_FILAMENT_WIDTH", Entry::Neutral([true, false, false])),
    ("QUERY_PROBE", Entry::Neutral([true, false, false])),
    ("QUERY_RAW_FILAMENT_WIDTH", Entry::Neutral([true, false, false])),
    ("RESET_FILAMENT_WIDTH_SENSOR", Entry::Neutral([true, false, false])),
    ("RESET_SMART_EFFECTOR", Entry::Row(3)),
    ("RESPOND", Entry::Neutral([true, false, false])),
    ("RESTART", Entry::Row(63)),
    ("RESTORE_DUAL_CARRIAGE_STATE", Entry::Row(3)),
    ("RESTORE_GCODE_STATE", Entry::Row(25)),
    ("RESUME", Entry::Row(62)),
    ("SAVE_CONFIG", Entry::Row(3)),
    ("SAVE_DUAL_CARRIAGE_STATE", Entry::Row(3)),
    ("SAVE_GCODE_STATE", Entry::Row(24)),
    ("SAVE_VARIABLE", Entry::Neutral([true, false, false])),
    ("SCREWS_TILT_CALCULATE", Entry::Row(13)),
    ("SDCARD_LOOP_BEGIN", Entry::Row(3)),
    ("SDCARD_LOOP_DESIST", Entry::Row(3)),
    ("SDCARD_LOOP_END", Entry::Row(3)),
    ("SDCARD_PRINT_FILE", Entry::Row(3)),
    ("SDCARD_RESET_FILE", Entry::Row(3)),
    ("SET_DIGIPOT", Entry::Row(3)),
    ("SET_DISPLAY_GROUP", Entry::Neutral([true, false, false])),
    ("SET_DISPLAY_TEXT", Entry::Neutral([true, false, false])),
    ("SET_DUAL_CARRIAGE", Entry::Row(3)),
    ("SET_EXTRUDER_ROTATION_DISTANCE", Entry::Row(3)),
    ("SET_FAN_SPEED", Entry::Neutral([true, false, false])),
    ("SET_FILAMENT_SENSOR", Entry::Neutral([true, false, false])),
    ("SET_GCODE_OFFSET", Entry::Row(23)),
    ("SET_GCODE_VARIABLE", Entry::Neutral([true, false, false])),
    ("SET_HEATER_TEMPERATURE", Entry::Row(46)),
    ("SET_IDLE_TIMEOUT", Entry::Neutral([true, false, false])),
    ("SET_INPUT_SHAPER", Entry::Neutral([true, false, false])),
    ("SET_KINEMATIC_POSITION", Entry::Row(32)),
    ("SET_LED", Entry::Neutral([true, false, false])),
    ("SET_LED_TEMPLATE", Entry::Neutral([true, false, false])),
    ("SET_PIN", Entry::Neutral([true, false, false])),
    ("SET_PRESSURE_ADVANCE", Entry::Neutral([true, false, false])),
    ("SET_PRINT_STATS_INFO", Entry::Neutral([true, false, false])),
    ("SET_RETRACTION", Entry::Neutral([true, false, false])),
    ("SET_SERVO", Entry::Neutral([true, false, false])),
    ("SET_SKEW", Entry::Row(66)),
    ("SET_SMART_EFFECTOR", Entry::Row(3)),
    ("SET_STEPPER_CARRIAGES", Entry::Row(3)),
    ("SET_STEPPER_ENABLE", Entry::Neutral([true, false, false])),
    ("SET_TEMPERATURE_FAN_TARGET", Entry::Neutral([true, false, false])),
    ("SET_TMC_CURRENT", Entry::Neutral([true, false, false])),
    ("SET_TMC_FIELD", Entry::Neutral([true, false, false])),
    ("SET_VELOCITY_LIMIT", Entry::Neutral([true, false, false])),
    ("SET_Z_THERMAL_ADJUST", Entry::Row(66)),
    ("SHAPER_CALIBRATE", Entry::Row(3)),
    ("SKEW_PROFILE", Entry::Row(66)),
    ("STATUS", Entry::Neutral([true, false, false])),
    ("STEPPER_BUZZ", Entry::Row(3)),
    ("SYNC_EXTRUDER_MOTION", Entry::Row(3)),
    ("T", Entry::Row(50)),
    ("TARE", Entry::Row(3)),
    ("TEMPERATURE_PROBE_CALIBRATE", Entry::Row(3)),
    ("TEMPERATURE_PROBE_COMPLETE", Entry::Row(3)),
    ("TEMPERATURE_PROBE_ENABLE", Entry::Row(3)),
    ("TEMPERATURE_PROBE_NEXT", Entry::Row(3)),
    ("TEMPERATURE_WAIT", Entry::Neutral([true, false, false])),
    ("TESTZ", Entry::Row(3)),
    ("TEST_RESONANCES", Entry::Row(3)),
    ("TUNING_TOWER", Entry::Row(3)),
    ("TURN_OFF_HEATERS", Entry::Row(45)),
    ("UPDATE_DELAYED_GCODE", Entry::Row(3)),
    ("Z_ENDSTOP_CALIBRATE", Entry::Row(3)),
    ("Z_OFFSET_APPLY_ENDSTOP", Entry::Row(3)),
    ("Z_OFFSET_APPLY_PROBE", Entry::Row(3)),
    ("Z_TILT_ADJUST", Entry::Row(13)),
    ("control flow", Entry::Row(2)),
    ("left out", Entry::Row(3)),
    ("macro", Entry::Row(1)),
    ("unknown command", Entry::Row(0)),
];
