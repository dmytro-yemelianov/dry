//! L3, the program of one machine (`docs/adr/0005-target-program.md`): what the printer is told, between the IR and the
//! text. The start of the profile owns the cold start, the design owns the print: its nozzle temperature and its fan are
//! written where they change, and until it has printed the printer waits for the nozzle before filament moves.
//!
//! [`lower`] is one walk over the start, the design and the end. Each step is written and read by the machine state
//! ([`crate::machine`]) at once, because what Dry adds depends on what the lines before it left. Nothing here judges the
//! file: `complete.rs` reads it back and knows only the text.

use crate::codec::CodecError;
use crate::complete::{known, part_of_255, prints, written, CompleteError};
use crate::emit::{
    emit_span, format_number as num, format_number_checked as num_checked, EmitParams,
    FirmwareFlavor, ModalState,
};
use crate::ir::{Segment, SegmentKind};
use crate::machine::{read, Distance, Event, Field, Firmware, Machine, State, Tool, Value, Whose};
use std::ops::Range;
use std::slice;

const BEFORE: &str = "design motion, written by Dry";
const AFTER: &str = "end of design motion";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Program {
    pub firmware: Firmware,
    pub steps: Vec<Step>,
    /// Which of the steps are the design.
    pub design: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    pub origin: Origin,
    pub operation: Operation,
}

/// Where a step comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Origin {
    /// This line of the start of the profile, from 1.
    Start(usize),
    /// This segment of the design, from 0. Of a motion it is the first.
    Design(usize),
    /// This line of the end of the profile, from 1.
    End(usize),
    /// Dry itself, for this reason.
    Rule(Rule),
}

/// Why Dry adds a step of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Rule {
    /// A motion needs its modes, and two notes say where the design is.
    Frame,
    Heat,
    Fan,
    /// The end runs in the mode of `E` that the profile means, and `E` counts from 0.
    EndMode,
}

/// What the printer is told. The numbers are known and finite; what has no operation here is [`Operation::Verbatim`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Operation {
    /// A line that somebody else wrote: the profile, or the design as `manual_gcode`. Only [`read`] says what it does.
    Verbatim(String),
    /// Numbers are mm.
    Units,
    /// X, Y and Z are absolute.
    Distance,
    ExtruderMode(Distance),
    /// The number that `E` counts from, in mm.
    ExtruderAt(f64),
    /// The target of the active nozzle.
    Nozzle {
        celsius: f64,
        wait: bool,
    },
    /// The part fan, from 0 to 1.
    Fan(f64),
    /// These segments, each a move or a dwell. It needs mm, absolute X, Y and Z, and relative `E`.
    Motion(Range<usize>),
    /// A comment.
    Note(&'static str),
}

pub(crate) struct Lowered {
    pub program: Program,
    /// The file, as the walk wrote and read it: each line with the number of its step.
    pub lines: Vec<(String, usize)>,
    /// The nozzle target at each segment, where it is known.
    pub targets: Vec<Option<f64>>,
    /// The machine behind the last line.
    pub after: State,
}

/// The program of a complete file, and its lines: the start, the modes, the design, the end in the mode of `E` that the
/// start leaves.
///
/// # Errors
///
/// [`CompleteError::Emit`] for what cannot be written. What the firmware makes of the file is not judged here.
pub(crate) fn lower(
    segments: &[Segment],
    firmware: Firmware,
    start: Vec<String>,
    end: Vec<String>,
) -> Result<Lowered, CompleteError> {
    let mut walk = Walk::new(segments, firmware);
    for (n, line) in (1..).zip(start) {
        walk.add(Origin::Start(n), Operation::Verbatim(line))?;
    }
    let relative = relative_e(walk.machine.state(), firmware);
    for operation in [
        Operation::Distance,
        Operation::Units,
        Operation::ExtruderMode(Distance::Relative),
        Operation::Note(BEFORE),
    ] {
        walk.add(Origin::Rule(Rule::Frame), operation)?;
    }

    let first = walk.program.steps.len();
    let mut targets = Vec::with_capacity(segments.len());
    for run in runs(segments) {
        let of_run = &segments[run.clone()];
        let before = walk.before();
        let (heat, fan) = (heat(&before, of_run)?, fan(&before, of_run)?);
        // What Dry sets counts as set: `M109` of RepRapFirmware may select a tool, and then the state knows no target.
        let target = match heat {
            Some(Operation::Nozzle { celsius, .. }) => Some(celsius),
            _ => known(before.target()),
        };
        targets.extend(of_run.iter().map(|_| target));
        for (rule, operation) in [(Rule::Heat, heat), (Rule::Fan, fan)] {
            if let Some(operation) = operation {
                walk.add(Origin::Rule(rule), operation)?;
            }
        }
        let is_verbatim = |n: &usize| segments[*n].kind == SegmentKind::ManualGcode;
        let verbatim = run.clone().find(is_verbatim);
        let motion = run.start..verbatim.unwrap_or(run.end);
        if !motion.is_empty() {
            walk.add(Origin::Design(motion.start), Operation::Motion(motion))?;
        }
        if let Some(n) = verbatim {
            for line in walk.writer.verbatim(n).map_err(fault)? {
                walk.add(Origin::Design(n), Operation::Verbatim(line))?;
            }
        }
    }
    walk.program.design = first..walk.program.steps.len();

    walk.add(Origin::Rule(Rule::Frame), Operation::Note(AFTER))?;
    if !relative {
        let absolute = Operation::ExtruderMode(Distance::Absolute);
        walk.add(Origin::Rule(Rule::EndMode), absolute)?;
    }
    // Before every end, for it may make `E` absolute itself: its `G1 E-1` would pull back the whole print.
    walk.add(Origin::Rule(Rule::EndMode), Operation::ExtruderAt(0.0))?;
    for (n, line) in (1..).zip(end) {
        walk.add(Origin::End(n), Operation::Verbatim(line))?;
    }
    Ok(Lowered {
        program: walk.program,
        lines: walk.lines,
        targets,
        after: walk.machine.state().clone(),
    })
}

/// The segments before which the rules are asked once: they state the same temperature and fan. A verbatim line may change
/// either, so it ends a run.
fn runs(segments: &[Segment]) -> impl Iterator<Item = Range<usize>> + '_ {
    let same = |a: &Segment, b: &Segment| {
        a.temperature == b.temperature && a.fan == b.fan && a.kind != SegmentKind::ManualGcode
    };
    segments.chunk_by(same).scan(0, |end, run| {
        let start = *end;
        *end += run.len();
        Some(start..*end)
    })
}

/// Whether `E` is known to be relative. On Klipper `G91` makes it so too.
fn relative_e(state: &State, firmware: Firmware) -> bool {
    let relative = Value::Known(Distance::Relative);
    state.e_mode == relative || firmware == Firmware::Klipper && state.distance == relative
}

fn fault(error: CodecError) -> CompleteError {
    CompleteError::Emit(error.to_string())
}

/// What a rule is told besides the run: how the machine stands before it.
struct Before<'a> {
    state: &'a State,
    /// Whether the printer has waited for the target of the active nozzle since it was set.
    waited: bool,
    /// Whether the design has printed.
    printed: bool,
}

impl Before<'_> {
    /// Of the active nozzle.
    fn target(&self) -> Value<f64> {
        self.state.nozzle.of(self.state.tool)
    }
}

/// The temperature that the run states, if the machine does not hold it. Until the design has printed the printer waits for
/// it, and before filament moves also for one that something else has set and nothing has waited for.
fn heat(before: &Before, run: &[Segment]) -> Result<Option<Operation>, CompleteError> {
    let (stated, target) = (run[0].temperature, before.target());
    let Some(celsius) = stated.or(known(target)) else {
        return Ok(None);
    };
    num_checked(celsius, "nozzle temperature").map_err(fault)?;
    let celsius = written(celsius);
    let changes = stated.is_some() && target != Value::Known(celsius);
    let wait = !before.printed;
    // Before a travel it would heat for a target that the design may lower behind it. `M109 S` of Marlin and
    // RepRapFirmware does not wait for the nozzle to cool.
    let moves = run.iter().any(|one| one.filament.value() != 0.0);
    let may_be_cold = moves && celsius > 0.0 && !before.waited;
    Ok((changes || wait && may_be_cold).then_some(Operation::Nozzle { celsius, wait }))
}

/// The fan that the run states, if the machine does not hold it.
fn fan(before: &Before, run: &[Segment]) -> Result<Option<Operation>, CompleteError> {
    let Some(fan) = run[0].fan else {
        return Ok(None);
    };
    if !(0.0..=1.0).contains(&fan) {
        let what = format!("the fan is {fan}, and it goes from 0 to 1");
        return Err(CompleteError::Emit(what));
    }
    let share = part_of_255(fan) / 255.0;
    let changes = before.state.number(Field::Fan) != Value::Known(share);
    Ok(changes.then_some(Operation::Fan(share)))
}

/// The program so far, and the machine behind it.
struct Walk<'a> {
    program: Program,
    writer: Writer<'a>,
    lines: Vec<(String, usize)>,
    machine: Machine,
    waited: Waited,
    /// Whether the design has printed. A purge in the start has not.
    printed: bool,
}

impl<'a> Walk<'a> {
    fn new(segments: &'a [Segment], firmware: Firmware) -> Self {
        Walk {
            program: Program {
                firmware,
                steps: Vec::new(),
                design: 0..0,
            },
            writer: Writer::new(segments, firmware),
            lines: Vec::new(),
            machine: Machine::start(Some(firmware)),
            waited: Waited::default(),
            printed: false,
        }
    }

    /// Adds a step: writes it, and reads its lines as the printer will.
    fn add(&mut self, origin: Origin, operation: Operation) -> Result<(), CompleteError> {
        let step = Step { origin, operation };
        let of_design = matches!(step.origin, Origin::Design(_));
        for line in self.writer.step(&step.operation).map_err(fault)? {
            let (read, _) = self.machine.line(&line);
            // Behind the first print nothing waits.
            if !self.printed {
                let state = self.machine.state();
                self.waited.follow(&line, state, self.program.firmware);
            }
            self.printed = self.printed || of_design && read.moves.iter().any(prints);
            self.lines.push((line, self.program.steps.len()));
        }
        self.program.steps.push(step);
        Ok(())
    }

    fn before(&self) -> Before<'_> {
        let state = self.machine.state();
        Before {
            state,
            waited: self.waited.0.contains(&state.tool),
            printed: self.printed,
        }
    }
}

/// The nozzles whose target the printer has waited for since it was set. The machine state does not hold it (ST-10).
#[derive(Default)]
struct Waited(Vec<Value<Tool>>);

impl Waited {
    /// `state` stands behind this line. An `M109` below `if`, or one that asks the state anything, may not run. Whatever
    /// else changes a target leaves it 0 or unknown.
    fn follow(&mut self, text: &str, state: &State, firmware: Firmware) {
        for command in read(text, firmware).commands {
            for one in &command.events {
                let tool = match one.event {
                    Event::SetNozzle(Whose::Active(_), _) => state.tool,
                    Event::SetNozzle(Whose::Tool(tool), _) => tool.map(Tool::Number),
                    _ => continue,
                };
                self.0.retain(|waited| *waited != tool);
                if command.name == "M109" && one.when.is_empty() && state.block.is_none() {
                    self.0.push(tool);
                }
            }
        }
    }
}

/// The words of G-code. One writer lives through a whole program, because a motion leaves out what did not change since the
/// last one.
struct Writer<'a> {
    segments: &'a [Segment],
    params: EmitParams,
    modal: ModalState,
}

impl<'a> Writer<'a> {
    fn new(segments: &'a [Segment], firmware: Firmware) -> Self {
        let flavor = match firmware {
            Firmware::Klipper => FirmwareFlavor::Klipper,
            Firmware::Marlin => FirmwareFlavor::Marlin,
            Firmware::RepRapFirmware => FirmwareFlavor::Duet,
        };
        Writer {
            segments,
            params: EmitParams {
                relative_e: true,
                flavor,
                ..EmitParams::default()
            },
            modal: ModalState::default(),
        }
    }

    /// One line, but for a motion.
    fn step(&mut self, operation: &Operation) -> Result<Vec<String>, CodecError> {
        let line = match operation {
            Operation::Motion(of) => {
                return emit_span(&self.segments[of.clone()], &self.params, &mut self.modal);
            }
            Operation::Verbatim(line) => line.clone(),
            Operation::Units => "G21".to_string(),
            Operation::Distance => "G90".to_string(),
            Operation::ExtruderMode(Distance::Absolute) => "M82".to_string(),
            Operation::ExtruderMode(Distance::Relative) => "M83".to_string(),
            Operation::ExtruderAt(at) => format!("G92 E{}", num(*at)),
            Operation::Nozzle { celsius, wait } => {
                let command = if *wait { "M109" } else { "M104" };
                format!("{command} S{}", num(*celsius))
            }
            Operation::Fan(share) => format!("M106 S{}", num(part_of_255(*share))),
            Operation::Note(text) => format!("; {text}"),
        };
        Ok(vec![line])
    }

    /// The lines of a verbatim segment. Emit is asked for what it refuses, a power, and not for the text: a blank line alone
    /// is none to it.
    fn verbatim(&mut self, n: usize) -> Result<Vec<String>, CodecError> {
        let segment = &self.segments[n];
        emit_span(slice::from_ref(segment), &self.params, &mut self.modal)?;
        let text = segment.manual_gcode.as_deref().unwrap_or_default();
        Ok(text.lines().map(str::to_string).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Distance::{Absolute, Relative};
    use crate::resolve::{resolve_checked, Design, ResolveParams};
    use serde_json::json;
    use Operation::*;

    /// A design in the form of its file, resolved.
    fn design(ops: serde_json::Value) -> Vec<Segment> {
        let design: Design = serde_json::from_value(json!({ "ops": ops })).unwrap();
        let toolpath = resolve_checked(&design, &ResolveParams::default()).unwrap();
        toolpath.segments
    }

    fn of_stage1(name: &str) -> Vec<Segment> {
        let path = format!(
            "{}/../../conformance/stage1/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        design(serde_json::from_str::<serde_json::Value>(&text).unwrap()["ops"].clone())
    }

    fn owned(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    }

    /// A start and an end that say some lines twice, one of them blank, and leave the nozzle to the design.
    fn profile() -> [Vec<String>; 2] {
        [
            owned(&["; start", "G28", "", "M117 on", "M104 S240", "M117 on", ""]),
            owned(&["", "G1 E-2 F1800", "M117 off", "M104 S0", "M117 off"]),
        ]
    }

    fn lowered(segments: &[Segment], firmware: Firmware) -> Lowered {
        let [start, end] = profile();
        lower(segments, firmware, start, end).unwrap()
    }

    /// Every kind of segment, and verbatim lines at each place where one can stand: first, last, alone, beside each other,
    /// beside dwells, and where the temperature or the fan changes.
    fn everything() -> Vec<Segment> {
        let mut segments = design(json!([
            {"op": "geometry", "width": 0.6, "height": 0.2},
            {"op": "manual_gcode", "text": "M117 first"},
            {"op": "temperature", "nozzle": 215.0},
            {"op": "extruder", "on": false},
            {"op": "move", "x": 0.0, "y": 0.0, "z": 0.2},
            {"op": "dwell", "seconds": 1.0},
            {"op": "manual_gcode", "text": "\n"},
            {"op": "manual_gcode", "text": "M117 a\n\nM117 a\n; b"},
            {"op": "dwell", "seconds": 1.0},
            {"op": "extruder", "on": true},
            {"op": "move", "x": 10.0, "y": 0.0, "z": 0.2},
            {"op": "fan", "speed": 0.5},
            {"op": "arc", "cx": 0.0, "cy": 0.0, "x": 0.0, "y": 10.0, "z": null, "clockwise": false},
            {"op": "manual_gcode", "text": "M104 S190\nM106 S9\nG4 P5"},
            {"op": "spline", "points": [[5.0, 25.0, null], [9.0, 5.0, null]]},
            {"op": "retract", "distance": 0.8, "speed": 1800.0},
            {"op": "temperature", "nozzle": 205.0},
            {"op": "dwell", "seconds": 0.5},
            {"op": "fan", "speed": 1.0},
            {"op": "dwell", "seconds": 0.5},
            {"op": "unretract", "distance": 0.8, "speed": 1800.0},
            {"op": "move", "x": 30.0, "y": 30.0, "z": 0.2},
            {"op": "manual_gcode", "text": "M117 last"}
        ]));
        // What the resolver does not make: a verbatim segment without text, and a dwell without a time.
        let mut nothing = segments[0].clone();
        nothing.manual_gcode = None;
        segments.insert(1, nothing);
        let mut timeless = segments[3].clone();
        assert_eq!(timeless.dwell_s.take(), Some(1.0));
        segments.insert(4, timeless);
        segments
    }

    /// One design to read: what stands in the program, where each step comes from, and the lines that it becomes.
    #[test]
    fn a_program_says_what_each_step_does_and_where_it_comes_from() {
        let segments = design(json!([
            {"op": "geometry", "width": 0.6, "height": 0.2},
            {"op": "temperature", "nozzle": 215.0},
            {"op": "extruder", "on": false},
            {"op": "move", "x": 0.0, "y": 0.0, "z": 0.2},
            {"op": "extruder", "on": true},
            {"op": "move", "x": 10.0, "y": 0.0, "z": 0.2},
            {"op": "dwell", "seconds": 1.5},
            {"op": "fan", "speed": 0.5},
            {"op": "move", "x": 20.0, "y": 0.0, "z": 0.2},
            {"op": "manual_gcode", "text": "M117 a\n\nM117 a"},
            {"op": "temperature", "nozzle": 205.0},
            {"op": "move", "x": 30.0, "y": 0.0, "z": 0.2}
        ]));
        let start = owned(&["G28", "M104 S240"]);
        let end = owned(&["G1 E-2 F1800", "M104 S0"]);
        let lowered = lower(&segments, Firmware::Marlin, start, end).unwrap();
        let Lowered { program, lines, .. } = lowered;
        let verbatim = |line: &str| Verbatim(line.to_string());
        let [frame, heat, fan, end_mode] =
            [Rule::Frame, Rule::Heat, Rule::Fan, Rule::EndMode].map(Origin::Rule);
        let wanted = [
            (Origin::Start(1), verbatim("G28"), "G28"),
            (Origin::Start(2), verbatim("M104 S240"), "M104 S240"),
            (frame, Distance, "G90"),
            (frame, Units, "G21"),
            (frame, ExtruderMode(Relative), "M83"),
            (frame, Note(BEFORE), "; design motion, written by Dry"),
            (
                heat,
                Nozzle {
                    celsius: 215.0,
                    wait: true,
                },
                "M109 S215",
            ),
            (
                Origin::Design(0),
                Motion(0..3),
                "G0 F8000 X0 Y0 Z0.2\nG1 F1000 X10 E0.498902\nG4 S1.5",
            ),
            (fan, Fan(128.0 / 255.0), "M106 S128"),
            (Origin::Design(3), Motion(3..4), "G1 X20 E0.498902"),
            (Origin::Design(4), verbatim("M117 a"), "M117 a"),
            (Origin::Design(4), verbatim(""), ""),
            (Origin::Design(4), verbatim("M117 a"), "M117 a"),
            (
                heat,
                Nozzle {
                    celsius: 205.0,
                    wait: false,
                },
                "M104 S205",
            ),
            (Origin::Design(5), Motion(5..6), "G1 X30 E0.498902"),
            (frame, Note(AFTER), "; end of design motion"),
            (end_mode, ExtruderMode(Absolute), "M82"),
            (end_mode, ExtruderAt(0.0), "G92 E0"),
            (Origin::End(1), verbatim("G1 E-2 F1800"), "G1 E-2 F1800"),
            (Origin::End(2), verbatim("M104 S0"), "M104 S0"),
        ];
        assert_eq!(program.firmware, Firmware::Marlin);
        assert_eq!(program.design, 6..15);
        assert_eq!(program.steps.len(), wanted.len());
        let mut written = Vec::new();
        for (n, (step, (origin, operation, text))) in program.steps.iter().zip(wanted).enumerate() {
            assert_eq!((step.origin, &step.operation), (origin, &operation), "{n}");
            written.extend(text.split('\n').map(|line| (line.to_string(), n)));
        }
        assert_eq!(lines, written);
    }

    /// Invariants 1, 2 and 5 of the decision. What the read-back of the file does not see, a dwell or an `M117`, is held
    /// here only.
    #[test]
    fn nothing_of_the_profile_or_the_design_is_lost_doubled_or_moved() {
        let segments = everything();
        for firmware in Firmware::ALL {
            let Lowered { program, .. } = lowered(&segments, firmware);
            let (before, rest) = program.steps.split_at(program.design.start);
            let (of_design, behind) = rest.split_at(program.design.len());

            let [start, end] = profile().map(|lines| (1..).zip(lines));
            let of_start = start.map(|(n, line)| (Origin::Start(n), Verbatim(line)));
            let of_end = end.map(|(n, line)| (Origin::End(n), Verbatim(line)));
            let of_profile = |steps: &[Step]| -> Vec<_> {
                let of_rule = |step: &&Step| !matches!(step.origin, Origin::Rule(_));
                let steps = steps.iter().filter(of_rule).cloned();
                steps.map(|step| (step.origin, step.operation)).collect()
            };
            assert_eq!(of_profile(before), of_start.collect::<Vec<_>>());
            assert_eq!(of_profile(behind), of_end.collect::<Vec<_>>());

            // By segment: `None` for a move or a dwell, else a verbatim line.
            let mut found = Vec::new();
            for step in of_design {
                match (step.origin, &step.operation) {
                    (Origin::Design(first), Motion(of)) => {
                        assert_eq!(first, of.start);
                        found.extend(of.clone().map(|n| (n, None)));
                    }
                    (Origin::Design(n), Verbatim(line)) => found.push((n, Some(line.as_str()))),
                    (Origin::Rule(Rule::Heat), Nozzle { .. }) => {}
                    (Origin::Rule(Rule::Fan), Fan(_)) => {}
                    other => panic!("{firmware:?}: {other:?} stands in the design"),
                }
            }
            let mut wanted = Vec::new();
            for (n, one) in segments.iter().enumerate() {
                match one.kind {
                    SegmentKind::ManualGcode => {
                        let text = one.manual_gcode.as_deref().unwrap_or_default();
                        wanted.extend(text.lines().map(|line| (n, Some(line))));
                    }
                    _ => wanted.push((n, None)),
                }
            }
            assert_eq!(found, wanted, "{firmware:?}");
        }
    }

    /// Invariants 3, 6 and 7: the program alone gives the file again, line by line, and who reads the file stands where
    /// the walk ended.
    #[test]
    fn the_lines_and_the_state_of_the_walk_are_those_of_the_program() {
        let segments = everything();
        for firmware in Firmware::ALL {
            let Lowered {
                program,
                lines,
                after,
                ..
            } = lowered(&segments, firmware);
            let mut writer = Writer::new(&segments, program.firmware);
            let mut again = Vec::new();
            for (n, step) in program.steps.iter().enumerate() {
                let of_step = writer.step(&step.operation).unwrap();
                again.extend(of_step.into_iter().map(|line| (line, n)));
            }
            assert_eq!(lines, again, "{firmware:?}");
            let mut machine = Machine::start(Some(firmware));
            for (line, _) in &lines {
                machine.line(line);
            }
            assert_eq!(machine.state(), &after, "{firmware:?}");

            let second = lowered(&segments, firmware);
            assert_eq!(
                (second.program, second.lines),
                (program, lines),
                "{firmware:?}"
            );
        }
    }

    /// The target that the wait writes is in effect, also where the state behind it knows none.
    #[test]
    fn what_dry_sets_is_the_target_of_the_run() {
        let segments = of_stage1("arc");
        for (tool, known) in [
            ("T0", true),
            // Nobody knows which tool that is, so the wait may select one.
            ("T{var.a}", false),
        ] {
            let (start, end) = (owned(&[tool, "G28", "M104 S210"]), owned(&["M140 S0"]));
            let lowered = lower(&segments, Firmware::RepRapFirmware, start, end).unwrap();
            assert!(lowered.lines.iter().any(|(line, _)| line == "M109 S210"));
            let target = lowered.after.nozzle.of(lowered.after.tool);
            assert_eq!(target.is_known(), known, "{tool}");
            assert_eq!(lowered.targets, vec![Some(210.0); segments.len()]);
        }
    }

    #[test]
    fn a_motion_may_be_cut_anywhere() {
        for name in ["arc", "channels"] {
            let segments = of_stage1(name);
            for firmware in Firmware::ALL {
                let mut writer = Writer::new(&segments, firmware);
                let whole = writer.step(&Motion(0..segments.len())).unwrap();
                assert!(whole.len() > 4);
                for cut in 1..segments.len() {
                    let mut writer = Writer::new(&segments, firmware);
                    let mut parts = writer.step(&Motion(0..cut)).unwrap();
                    parts.extend(writer.step(&Motion(cut..segments.len())).unwrap());
                    assert_eq!(parts, whole, "{firmware:?} {name} {cut}");
                }
            }
        }
    }

    /// The state behind the line of an operation that stands behind `before`.
    fn behind(operation: &Operation, firmware: Firmware, before: &State) -> State {
        let lines = Writer::new(&[], firmware).step(operation).unwrap();
        assert_eq!(lines.len(), 1, "{operation:?}");
        let mut state = before.clone();
        let step = state.step(&read(&lines[0], firmware));
        assert!(step.moves.is_empty() && step.refused.is_empty());
        state
    }

    /// Invariant 4. No field of this state is as an operation of Dry leaves it, and what the operation does not name has to
    /// stay. The exceptions of the decision are written down where they are.
    #[test]
    fn an_operation_of_dry_changes_only_what_it_names() {
        let mut busy = State::start(Firmware::Klipper);
        busy.numbers = busy.numbers.map(|_| Value::Known(7.0));
        busy.distance = Value::Known(Relative);
        busy.tool = Value::Known(Tool::Number(1.0));
        for of_tools in [&mut busy.nozzle, &mut busy.flow] {
            of_tools.every = Value::Known(7.0);
            of_tools.tools = vec![(0.0, Value::Known(8.0)), (1.0, Value::Known(9.0))];
        }
        let number = |field: Field, to: f64| {
            move |state: &mut State| state.numbers[field as usize] = Value::Known(to)
        };
        for firmware in Firmware::ALL {
            let changes = |operation: Operation, names: &dyn Fn(&mut State)| {
                for e_mode in [Absolute, Relative].map(Value::Known) {
                    let (mut before, mut wanted) = (busy.clone(), busy.clone());
                    (before.e_mode, wanted.e_mode) = (e_mode, e_mode);
                    names(&mut wanted);
                    let state = behind(&operation, firmware, &before);
                    assert_eq!(state, wanted, "{firmware:?} {operation:?}");
                }
            };
            changes(Units, &number(Field::Units, 1.0));
            changes(Distance, &|state| {
                state.distance = Value::Known(Absolute);
                // `G90` of Marlin is also the mode of `E`.
                if firmware == Firmware::Marlin {
                    state.e_mode = Value::Known(Absolute);
                }
            });
            for mode in [Absolute, Relative] {
                let names = |state: &mut State| state.e_mode = Value::Known(mode);
                changes(ExtruderMode(mode), &names);
            }
            changes(ExtruderAt(0.0), &number(Field::E, 0.0));
            changes(Note(BEFORE), &|_| {});
            changes(Note(AFTER), &|_| {});

            for share in [0.0, 128.0 / 255.0, 1.0] {
                changes(Fan(share), &number(Field::Fan, share));
            }
            // RepRapFirmware reads `S1` as full speed.
            let least = match firmware {
                Firmware::RepRapFirmware => 1.0,
                _ => 1.0 / 255.0,
            };
            changes(Fan(1.0 / 255.0), &number(Field::Fan, least));

            // Marlin reads whole degrees.
            let half = match firmware {
                Firmware::Marlin => 205.0,
                _ => 205.5,
            };
            for (celsius, read) in [(0.0, 0.0), (205.0, 205.0), (205.5, half)] {
                for wait in [true, false] {
                    let names = |state: &mut State| state.nozzle.tools[1].1 = Value::Known(read);
                    changes(Nozzle { celsius, wait }, &names);
                }
            }
        }

        // `M109` of RepRapFirmware selects tool 0 if none is, and the files of a tool change may do anything to these.
        let (celsius, wait) = (205.0, true);
        busy.tool = Value::Known(Tool::None);
        let state = behind(&Nozzle { celsius, wait }, Firmware::RepRapFirmware, &busy);
        assert_eq!(state.tool, Value::Known(Tool::Number(0.0)));
        use Field::{Ox, Oy, Oz, Retracted, E, X, Y, Z};
        let lost = [X, Y, Z, Ox, Oy, Oz, E, Field::Fan, Retracted];
        for field in lost {
            assert!(!state.number(field).is_known(), "{field:?}");
            busy.numbers[field as usize] = state.number(field);
        }
        assert!(!state.nozzle.every.is_known() && state.nozzle.tools.is_empty());
        (busy.tool, busy.nozzle) = (state.tool, state.nozzle.clone());
        assert_eq!(state, busy);
    }
}
