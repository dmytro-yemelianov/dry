//! A few lines by hand. The generated programs, and those of `odd()`, are compared with the machine model by
//! `tools/state_model_diff.py`; the values here come from the sources that `effects.toml` names.

use super::event::{Amount, Event, Guarded, Question, Whose};
use super::state::{Distance, Feed, Field, NUMBERS};
use super::table::{EVERYTHING, NAMES};
use super::Value::{Known, Unknown};
use super::*;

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
fn the_table_is_sorted_by_name_and_everything_is_all_but_what_f_means() {
    assert!(NAMES.is_sorted_by(|a, b| a.0 < b.0));
    assert_eq!(EVERYTHING.len(), NUMBERS + 6);
    assert!(!EVERYTHING.contains(&Field::FMode));
}
