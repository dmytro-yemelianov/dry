//! A few lines by hand. The generated programs, and those of `odd()`, are compared with the machine model by
//! `tools/state_model_diff.py`; the values here come from the sources that `effects.toml` names.

use super::event::{Amount, Event, Guarded, Question, Turn, Whose};
use super::read::by_name;
use super::state::{Distance, Feed, Field, NUMBERS, TOOLS};
use super::table::{EVERYTHING, NAMES};
use super::Value::{Known, Unknown};
use super::*;
use std::cell::Cell;
use std::cmp::Ordering;

const STATED: &str = "G21\nG90\nM82\nG92 E0\nG1 X10 Y10 Z0.3 F1200\n";

/// What the last line of a program did, and the machine after it.
fn ran(firmware: Option<Firmware>, program: &str) -> (Machine, Step, bool) {
    let mut machine = Machine::start(firmware);
    let mut last = (Step::default(), false);
    for line in program.lines() {
        last = machine.line(line);
    }
    (machine, last.0, last.1)
}

/// The filament of the last line on Klipper, Marlin and RepRapFirmware, which has to be told its tool. On Klipper `T0` may
/// be a macro, after which nothing is known.
fn pushed(program: &str) -> [Value<f64>; 3] {
    Firmware::ALL.map(|firmware| {
        let tool = match firmware {
            Firmware::RepRapFirmware => "T0\nG1 X10 Y10 Z0.3",
            _ => "",
        };
        let (_, step, _) = ran(
            Some(firmware),
            &format!("{STATED}{tool}\nG92 E0\n{program}"),
        );
        step.moves[0].filament
    })
}

fn at(machine: &Machine, field: Field) -> Value<f64> {
    machine.state().numbers[field as usize]
}

#[test]
fn a_job_starts_with_what_no_file_has_to_state() {
    for firmware in Firmware::ALL {
        let state = State::start(firmware);
        assert_eq!(state.numbers[0], Unknown("never stated"));
        assert_eq!(state.numbers[Field::E as usize], Known(0.0));
        assert!(!state.distance.is_known() && !state.e_mode.is_known());
        assert_eq!(state.flow, PerTool::all(Known(1.0)));
        assert_eq!(state.stopped, Known(None));
    }
}

#[test]
fn a_relative_e_counts_as_each_firmware_counts_it() {
    assert_eq!(
        pushed("M83\nG1 E5\nM82\nG1 E6"),
        [Known(1.0), Known(1.0), Known(6.0)]
    );
    // On Klipper E is relative while G91 holds, and only on Marlin G90 brings M82 back.
    assert_eq!(
        pushed("G1 E5\nG91\nG1 E6"),
        [Known(6.0), Known(6.0), Known(1.0)]
    );
    assert_eq!(
        pushed("G1 E5\nM83\nG90\nG1 E6"),
        [Known(6.0), Known(1.0), Known(6.0)]
    );
    assert_eq!(pushed("G1 X20 E2\nG1 X30 E5"), [Known(3.0); 3]);
}

#[test]
fn a_line_has_the_commands_that_its_firmware_runs() {
    let set = |event| {
        vec![Guarded {
            when: vec![],
            event,
        }]
    };
    let amount = |value| Amount {
        value: Known(value),
        then: &[],
    };
    let events = |firmware| -> Vec<_> {
        let line = read("M104 S20 M106 S255", firmware);
        line.commands.into_iter().map(|one| one.events).collect()
    };
    let nozzle = set(Event::SetNozzle(Whose::Active(Some(0.0)), amount(20.0)));
    let fan = set(Event::SetFan(amount(1.0)));
    assert_eq!(events(Firmware::RepRapFirmware), [nozzle, fan]);
    let nozzle = set(Event::SetNozzle(Whose::Active(None), amount(255.0)));
    assert_eq!(events(Firmware::Klipper), [nozzle]);
}

#[test]
fn an_arc_keeps_its_direction_and_its_centre() {
    let turn = |firmware, program: &str| {
        let (_, step, _) = ran(Some(firmware), &format!("{STATED}{program}"));
        step.moves[0].turn
    };
    let of = |clockwise, x, y| {
        Some(Turn {
            clockwise,
            to_centre: [x, y],
        })
    };
    for firmware in Firmware::ALL {
        let arc = turn(firmware, "G2 X12 Y12 I2 J0.5");
        assert_eq!(arc, of(true, Known(2.0), Known(0.5)));
        let arc = turn(firmware, "G3 X10 Y14 J2");
        assert_eq!(arc, of(false, Known(0.0), Known(2.0)));
        assert_eq!(turn(firmware, "G1 X12"), None);
    }
    let other = Unknown("the arc is not in the plane XY");
    let radius = Unknown("R gives the radius of an arc and not its centre");
    // Whether Marlin has G18 and G20 depends on the build.
    let rrf = |program| turn(Firmware::RepRapFirmware, program);
    let arc = rrf("G20\nG2 X1 Y1 I1 J0");
    assert_eq!(arc, of(true, Known(25.4), Known(0.0)));
    assert_eq!(rrf("G18\nG2 X12 Z1 I2 K0"), of(true, other, other));
    assert_eq!(rrf("G2 X12 R8"), of(true, radius, radius));
}

#[test]
fn what_only_the_state_can_answer_is_left_to_it() {
    let line = read("G1 X5 F2", Firmware::RepRapFirmware);
    let asked: Vec<_> = line.commands[0]
        .events
        .iter()
        .map(|one| &one.when)
        .collect();
    assert_eq!(*asked[0], [Question::Feed(Feed::Rate)]);
    let (machine, step, _) = ran(
        Some(Firmware::RepRapFirmware),
        &format!("{STATED}G93\nG1 X5 F2"),
    );
    assert_eq!(at(&machine, Field::Feedrate), Known(1200.0));
    assert_eq!(step.moves[0].feedrate, Unknown("F is a time after G93"));
}

#[test]
fn the_first_reason_stays() {
    let (machine, _, _) = ran(Some(Firmware::Marlin), &format!("{STATED}G28\nM600"));
    assert_eq!(at(&machine, Field::X), Unknown("homing"));
    let why = "a filament change moves the head and the filament";
    assert_eq!(at(&machine, Field::Ox), Unknown(why));
    assert_eq!(machine.state().distance, Known(Distance::Absolute));
}

#[test]
fn a_firmware_ends_the_print_or_refuses_the_command() {
    let (machine, _, _) = ran(Some(Firmware::Klipper), "G90\nG1 Y5 X\nG91");
    let stopped = &machine.state().stopped;
    assert!(matches!(stopped, Known(Some(stop)) if stop.to_string() == "no number behind X"));
    assert_eq!(machine.state().distance, Known(Distance::Absolute));
    let (machine, step, _) = ran(Some(Firmware::RepRapFirmware), "G90\nM104 S M83");
    assert_eq!(step.refused, ["S"]);
    assert_eq!(machine.state().e_mode, Known(Distance::Relative));
    assert_eq!(machine.state().stopped, Known(None));
}

#[test]
fn a_line_below_if_may_not_run() {
    let program = format!("{STATED}if {{a}}\n  G91\n  M82\n  G1 X50 F1200\nG1 E1");
    let (machine, _, _) = ran(Some(Firmware::RepRapFirmware), &program);
    let state = machine.state();
    assert!(!state.distance.is_known() && !state.numbers[0].is_known());
    assert_eq!(state.e_mode, Known(Distance::Absolute));
    assert_eq!(at(&machine, Field::E), Known(1.0));
}

#[test]
fn without_a_name_a_line_is_reported_where_the_firmwares_part() {
    let reported = |program: &str| ran(None, &format!("{STATED}{program}")).2;
    for line in [
        "G1 X20",
        "G1 X20 E1\nG1 X30 E2",
        "M82",
        "G1 X20 ; G91",
        "M140 S60",
        "M117 G91",
        "G20\nG1 X20\nG1 X30",
    ] {
        assert!(!reported(line), "{line}");
    }
    for line in [
        "M83\nG90",
        "G1 X20 M83",
        "M106 S1",
        "G20",
        "M106 P2 S255",
        "M220 S50\nG1 E-1",
    ] {
        assert!(reported(line), "{line}");
    }
    // Not again for a value that differed before, and known again once all three have it.
    assert!(!reported("M106 S1\nM140 S60"));
    let (machine, _, _) = ran(None, &format!("{STATED}M106 S1\nM106 S255"));
    assert_eq!(at(&machine, Field::Fan), Known(1.0));
}

#[test]
fn an_expression_may_name_another_tool_than_the_active_one() {
    let temperature = |program: &str| {
        let program = format!("{STATED}{program}\nG1 X20 E1");
        ran(Some(Firmware::RepRapFirmware), &program).1.moves[0].temperature
    };
    assert_eq!(temperature("M104 S50"), Known(50.0));
    assert!(!temperature("M104 T{a} S200").is_known());
    assert!(!temperature("M104 S50\nM104 T{a} S200").is_known());
}

/// What a line costs grows with the tools that the state knows, so their number is limited.
#[test]
fn a_file_cannot_make_every_line_dearer() {
    for firmware in Firmware::ALL.map(Some).into_iter().chain([None]) {
        let mut machine = Machine::start(firmware);
        let mut most = 0;
        for tool in 0..3 * TOOLS {
            machine.line(&format!("M104 T{tool} S200"));
            machine.line(&format!("M221 T{tool} S50"));
            let state = machine.state();
            most = most
                .max(state.nozzle.tools.len())
                .max(state.flow.tools.len());
        }
        assert!(most > 0 && most <= Firmware::ALL.len() * TOOLS, "{most}");
    }
    // Neither can a block, after which two states are joined.
    let mut machine = Machine::start(Some(Firmware::RepRapFirmware));
    machine.line("if {a}");
    for tool in 0..3 * TOOLS {
        machine.line(&format!("  M98 P\"a\" M104 T{tool} S200"));
        assert!(machine.state().nozzle.tools.len() <= TOOLS);
    }
}

/// `step` copies the state for every line, so nothing that it keeps may be as long as a line can be.
#[test]
fn the_state_keeps_no_text_of_the_file() {
    let kept = |firmware, line: &dyn Fn(&str) -> String, length: usize| {
        let (machine, _, _) = ran(firmware, &line(&"1".repeat(length)));
        format!("{:?}", machine.state()).len()
    };
    let lines: [&dyn Fn(&str) -> String; 10] = [
        &|long| format!("ACTIVATE_EXTRUDER EXTRUDER=a{long}"),
        &|long| format!("ACTIVATE_EXTRUDER {long}"),
        &|long| format!("SET_GCODE_OFFSET X=a{long}"),
        &|long| format!("START_PRINT_{long} A={long}"),
        &|long| format!("G28 Xa{long}"),
        &|long| format!("M104 Sa{long}"),
        &|long| format!("M117 {long}"),
        &|long| format!("if {{a{long}}}"),
        &|long| format!("G1 X5 ; {long}"),
        &|long| "G1 X5 M104 S G1 H1 X6 ".repeat(long.len()),
    ];
    for firmware in Firmware::ALL.map(Some).into_iter().chain([None]) {
        for (n, line) in lines.iter().enumerate() {
            let (short, long) = (kept(firmware, line, 10), kept(firmware, line, 1_000));
            assert_eq!(short, long, "{firmware:?}, line {n}");
        }
    }
}

/// A word that counts how often it is compared.
struct Counted<'a>(usize, &'a Cell<usize>);

impl Ord for Counted<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.1.set(self.1.get() + 1);
        self.0.cmp(&other.0)
    }
}

impl PartialOrd for Counted<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Counted<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Counted<'_> {}

#[test]
fn a_word_is_not_compared_with_every_other_word() {
    let compared = |words: usize| {
        let count = Cell::new(0);
        let said = (0..words).map(|n| (Counted(n, &count), String::new()));
        assert_eq!(by_name(said.collect(), false).len(), words);
        count.get()
    };
    // Each with all before it would be 4 times as many for twice the words.
    assert!(compared(8_000) < 3 * compared(4_000));
}

#[test]
fn the_table_is_sorted_by_name_and_everything_is_all_but_what_f_means() {
    assert!(NAMES.is_sorted_by(|a, b| a.0 < b.0));
    assert_eq!(EVERYTHING.len(), NUMBERS + 6);
    assert!(!EVERYTHING.contains(&Field::FMode));
}
