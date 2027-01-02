//! A complete file for a printer: the start sequence of the profile, the modes, the motion of the design, the end
//! sequence in the mode of `E` that the profile means. The start owns the cold start, the design owns the print: its
//! nozzle temperature and its fan are written where they change, and until it has printed the printer waits for the
//! nozzle before filament moves. Whatever is written is read back through the machine state ([`crate::machine`]) before
//! anyone gets it, so what a firmware makes of the file is known to be the design.
//!
//! Nothing here sets the bed, selects a tool or tilts one: a design that needs another tool than the active one, or
//! states another orientation than (0, 0, 1), gets no file.

use crate::emit::{
    emit_span, format_number as num, format_number_checked as num_checked, EmitParams,
    FirmwareFlavor, ModalState, SplineFlatteningIterator,
};
use crate::ir::{Segment, SegmentKind, Toolpath};
use crate::machine::{
    read, Distance, Event, Field, Firmware, Kind, Machine, Move, State, Stop, Tool, Value, Whose,
};
use crate::profile::{GcodeProcedure, Profile};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::fmt;

/// The writer rounds to 6 decimals, so a number of the file is this close to the one of the IR.
const ROUNDING: f64 = 0.0000005;
/// What the numbers of the writer are written in.
const MODES: [&str; 3] = ["G90", "G21", "M83"];
const BEFORE: &str = "; design motion, written by Dry";
const AFTER: &str = "; end of design motion";
/// Before every end, for it may make `E` absolute itself: its `G1 E-1` would pull back the whole print.
const FROM_ZERO: &str = "G92 E0";
const AXES: [&str; 3] = ["X", "Y", "Z"];

/// A file that [`read_back`] accepted.
#[derive(Debug, Clone, PartialEq)]
pub struct CompleteFile {
    pub lines: Vec<String>,
    /// 1-based numbers of the first and the last line of the design's motion.
    pub design_lines: (usize, usize),
    /// Every move the machine state made of the file, in order, start and end sequences included.
    pub moves: Vec<FileMove>,
    /// Of the design's motion, as read back from the file. Millimetres.
    pub facts: FileFacts,
    /// What the reader of a good file must know, in the order of the file.
    pub warnings: Vec<String>,
}

/// A move as the machine makes it, in mm and mm/min. `None` is a value the machine state does not know. It occurs only
/// outside `design_lines`, and in the start of the first move of the design.
#[derive(Debug, Clone, PartialEq)]
pub struct FileMove {
    /// 1-based.
    pub line: usize,
    pub start: [Option<f64>; 3],
    pub end: [Option<f64>; 3],
    pub filament: Option<f64>,
    pub feedrate: Option<f64>,
    /// Of an arc. `None` for a straight move.
    pub turn: Option<FileTurn>,
}

/// How an arc gets from its start to its end.
#[derive(Debug, Clone, PartialEq)]
pub struct FileTurn {
    pub clockwise: bool,
    /// From the start to the centre along X and Y, in mm. `None` is a value the machine state does not know.
    pub to_centre: [Option<f64>; 2],
}

/// A move prints if it pushes filament and the head moves. `filament` is of all moves, so a prime in place counts and a
/// retraction counts against it. `extents` are of the moves that print: `[[x lo, x hi], [y lo, y hi], [z lo, z hi]]`.
#[derive(Debug, Clone, PartialEq)]
pub struct FileFacts {
    pub printed_length: f64,
    pub filament: f64,
    pub extents: [[f64; 2]; 3],
}

/// Why there is no file.
#[derive(Debug, Clone, PartialEq)]
pub enum CompleteError {
    /// The profile names no firmware, or one that is not Klipper, Marlin or Duet.
    Firmware(String),
    /// The profile has no start sequence, or one without a command.
    NoStart,
    /// The same of the end sequence.
    NoEnd,
    /// The design has no move that prints.
    Empty,
    /// The firmware refuses a command of the file, or the command ends the print before the file does. `word` is the word it
    /// stumbles over, or what is wrong with the command.
    Refused {
        line: usize,
        word: String,
    },
    /// The machine state read a line differently from the IR.
    ReadBack {
        line: usize,
        what: String,
    },
    Emit(String),
    /// Before the first move of the design no command of the file homes these axes.
    NotHomed(Vec<&'static str>),
    /// Where filament moves first, or is pushed later, no nozzle target above 0 is known. Why: what the target is and since
    /// when, or the command that left it unknown.
    NoNozzleTemperature(String),
}

impl fmt::Display for CompleteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Firmware(what) => write!(
                f,
                "{what}: a complete file can be written for klipper, marlin and duet"
            ),
            Self::NoStart => {
                f.write_str("the start sequence of the profile (`start_gcode`) has no command")
            }
            Self::NoEnd => {
                f.write_str("the end sequence of the profile (`end_gcode`) has no command")
            }
            Self::Empty => f.write_str("the design has no move that prints"),
            Self::Refused { line, word } => write!(
                f,
                "line {line} of the file: the firmware refuses the command: {word}"
            ),
            Self::ReadBack { line, what } => write!(f, "line {line} of the file: {what}"),
            Self::Emit(what) => write!(f, "the motion cannot be written: {what}"),
            Self::NotHomed(axes) => write!(
                f,
                "no command homes {} before the first move of the design, so the printer does not know where that is. \
                 Put `G28` in the start of the profile",
                match axes.as_slice() {
                    [] => String::new(),
                    [one] => one.to_string(),
                    [others @ .., last] => format!("{} and {last}", others.join(", ")),
                }
            ),
            Self::NoNozzleTemperature(why) => write!(
                f,
                "nothing is known to heat the nozzle where filament moves: {why}. State a temperature above 0 in the design \
                 before that, or heat in the start of the profile with a command whose effect Dry knows, such as `M109 S210` \
                 (on RepRapFirmware behind `T0`)"
            ),
        }
    }
}

impl std::error::Error for CompleteError {}

/// Writes the file for the firmware of the profile and reads it back.
///
/// # Errors
///
/// Every [`CompleteError`]. There is no way to get lines that were not read back.
pub fn complete_file(
    toolpath: &Toolpath,
    profile: &Profile,
) -> Result<CompleteFile, CompleteError> {
    compose(toolpath, profile).map(|(file, _)| file)
}

/// The toolpath with every unset nozzle temperature replaced by the nozzle target in force at that segment, as the
/// machine state reads the complete file: what the start leaves, or what a verbatim line of the design set since. Where
/// that is unknown it stays unset.
///
/// # Errors
///
/// Those of [`complete_file`], so [`CompleteError::NoNozzleTemperature`] when filament moves first and there is neither.
pub fn in_effect(toolpath: &Toolpath, profile: &Profile) -> Result<Toolpath, CompleteError> {
    let (_, targets) = compose(toolpath, profile)?;
    let mut toolpath = toolpath.clone();
    for (segment, target) in toolpath.segments.iter_mut().zip(targets) {
        segment.temperature = segment.temperature.or(target);
    }
    Ok(toolpath)
}

/// The file, and the nozzle target at each segment of the toolpath where it is known.
fn compose(
    toolpath: &Toolpath,
    profile: &Profile,
) -> Result<(CompleteFile, Vec<Option<f64>>), CompleteError> {
    let Some(flavor) = profile.stated_flavor() else {
        let what = match &profile.firmware.flavor {
            Some(name) => format!("the firmware {name:?} of the profile is not known"),
            None => "the profile names no firmware".to_string(),
        };
        return Err(CompleteError::Firmware(what));
    };
    let firmware = firmware(flavor)?;
    let start = procedure(&profile.start_gcode, firmware).ok_or(CompleteError::NoStart)?;
    let end = procedure(&profile.end_gcode, firmware).ok_or(CompleteError::NoEnd)?;
    let params = EmitParams {
        relative_e: true,
        flavor,
        ..EmitParams::default()
    };

    let mut lines = start;
    let mut machine = Machine::start(Some(firmware));
    let mut waited = Waited::default();
    for line in &lines {
        machine.line(line);
        waited.follow(line, machine.state(), firmware);
    }
    let relative = relative_e(machine.state(), firmware);
    for line in MODES.iter().chain(&[BEFORE]) {
        machine.line(line);
        lines.push(line.to_string());
    }
    let first = lines.len() + 1;
    let (motion, targets) = motion(toolpath, &params, firmware, &mut machine, waited)?;
    lines.extend(motion);
    let design_lines = (first, lines.len());
    lines.push(AFTER.to_string());
    if !relative {
        lines.push("M82".to_string());
    }
    lines.push(FROM_ZERO.to_string());
    lines.extend(end);
    for line in &lines[design_lines.1..] {
        machine.line(line);
    }

    let (moves, facts) = read_back(&lines, flavor, toolpath, design_lines)?;
    let of_design = first..=design_lines.1;
    let arcs = moves
        .iter()
        .filter(|one| one.turn.is_some() && of_design.contains(&one.line));
    let mut warnings: Vec<_> = what_arcs_need(arcs.count(), firmware).into_iter().collect();
    warnings.extend(still_hot(machine.state(), firmware));
    let file = CompleteFile {
        lines,
        design_lines,
        moves,
        facts,
        warnings,
    };
    Ok((file, targets))
}

/// Whether `E` is known to be relative. On Klipper `G91` makes it so too.
fn relative_e(state: &State, firmware: Firmware) -> bool {
    let relative = Value::Known(Distance::Relative);
    state.e_mode == relative || firmware == Firmware::Klipper && state.distance == relative
}

/// What a printer needs for the arcs of a design, if it may not have it.
fn what_arcs_need(arcs: usize, firmware: Firmware) -> Option<String> {
    let needs = match firmware {
        _ if arcs == 0 => return None,
        Firmware::Klipper => {
            "Klipper runs `G2` and `G3` only with a `[gcode_arcs]` section in `printer.cfg`"
        }
        Firmware::Marlin => {
            "Marlin runs `G2` and `G3` only if it is built with `ARC_SUPPORT`, which is on by default and which small \
             boards turn off"
        }
        Firmware::RepRapFirmware => return None,
    };
    Some(format!(
        "arcs in the design: {arcs}. {needs}. Without it the arcs are missing, and the move after each starts elsewhere"
    ))
}

/// The nozzles and the bed that the file is known to leave with a target above 0, and the command that turns each off.
fn still_hot(state: &State, firmware: Firmware) -> Vec<String> {
    let after = match firmware {
        Firmware::RepRapFirmware => {
            ". This firmware runs `stop.g` after a job, or turns the heaters off if there is none"
        }
        _ => "",
    };
    let hot = |what: &str, target, off: &str| {
        let celsius = known(target).filter(|celsius| *celsius > 0.0)?;
        Some(format!(
            "after the last line of the file the target of {what} is still {} °C. `{off}` in the end of the profile \
             turns it off{after}",
            num(celsius)
        ))
    };
    let active = hot("the nozzle", state.nozzle.of(state.tool), "M104 S0");
    let others = (state.nozzle.tools.iter())
        .filter(|(tool, _)| state.tool != Value::Known(Tool::Number(*tool)))
        .filter_map(|(tool, target)| {
            let tool = num(*tool);
            hot(
                &format!("the nozzle of tool {tool}"),
                *target,
                &format!("M104 T{tool} S0"),
            )
        });
    let bed = hot("the bed", state.number(Field::Bed), "M140 S0");
    active.into_iter().chain(others).chain(bed).collect()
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

/// The lines of the design. `machine` and `waited` stand behind the line before them, and `machine` behind the last of
/// them afterwards. A temperature or a fan that the machine does not hold already is written before its segment. Until the
/// design has printed, the printer waits for the temperature, and before filament moves also for one that something else
/// has set and nothing has waited for. With them the nozzle target at each segment.
fn motion(
    toolpath: &Toolpath,
    params: &EmitParams,
    firmware: Firmware,
    machine: &mut Machine,
    mut waited: Waited,
) -> Result<(Vec<String>, Vec<Option<f64>>), CompleteError> {
    let fault = |error: crate::codec::CodecError| CompleteError::Emit(error.to_string());
    // A verbatim line may change either, so it ends a run.
    let same = |a: &Segment, b: &Segment| {
        a.temperature == b.temperature && a.fan == b.fan && a.kind != SegmentKind::ManualGcode
    };
    let (mut lines, mut modal, mut printed) = (Vec::new(), ModalState::default(), false);
    let mut targets = Vec::new();
    for run in toolpath.segments.chunk_by(same) {
        let (from, state) = (lines.len(), machine.state());
        let mut target = state.nozzle.of(state.tool);
        if let Some(celsius) = run[0].temperature.or(known(target)) {
            let word = num_checked(celsius, "nozzle temperature").map_err(fault)?;
            let wanted = Value::Known(written(celsius));
            let changes = run[0].temperature.is_some() && target != wanted;
            // Before a travel it would heat for a target that the design may lower behind it. `M109 S` of Marlin and
            // RepRapFirmware does not wait for the nozzle to cool.
            let moves = run.iter().any(|one| one.filament.value() != 0.0);
            let waits =
                !printed && moves && written(celsius) > 0.0 && !waited.0.contains(&state.tool);
            if changes || waits {
                let command = if printed { "M104" } else { "M109" };
                lines.push(format!("{command} S{word}"));
                target = wanted;
            }
        }
        // For the segments that state none. Only a verbatim one changes it, and that is the last of its run.
        targets.extend(run.iter().map(|_| known(target)));
        if let Some(fan) = run[0].fan {
            if !(0.0..=1.0).contains(&fan) {
                let what = format!("the fan is {fan}, and it goes from 0 to 1");
                return Err(CompleteError::Emit(what));
            }
            if state.number(Field::Fan) != Value::Known(part_of_255(fan) / 255.0) {
                lines.push(format!("M106 S{}", num(part_of_255(fan))));
            }
        }
        let of_run = emit_span(run, params, &mut modal).map_err(fault)?;
        // No text is no line, and for `emit_span` a blank verbatim line alone is no text.
        let verbatim = run.last().and_then(|last| last.manual_gcode.as_ref());
        if of_run.is_empty() && verbatim.is_some_and(|text| text.lines().next().is_some()) {
            lines.push(String::new());
        }
        lines.extend(of_run);
        for line in &lines[from..] {
            let (step, _) = machine.line(line);
            if !printed {
                waited.follow(line, machine.state(), firmware);
            }
            printed = printed || step.moves.iter().any(prints);
        }
    }
    Ok((lines, targets))
}

/// The `S` of `M106`: a whole number up to 255.
fn part_of_255(fan: f64) -> f64 {
    (fan * 255.0).round()
}

/// Whether a move pushes filament while the head moves.
fn prints(one: &Move) -> bool {
    known(one.filament).is_some_and(|filament| filament > 0.0)
        && (one.turn.is_some() || one.start != one.end)
}

/// The target of the active nozzle, and the line that left it so.
struct Nozzle {
    target: Value<f64>,
    since: Option<(usize, String)>,
}

impl Nozzle {
    fn of(state: &State) -> Self {
        Nozzle {
            target: state.nozzle.of(state.tool),
            since: None,
        }
    }

    fn follow(&mut self, line: usize, text: &str, state: &State) {
        let now = state.nozzle.of(state.tool);
        if now != self.target {
            self.since = Some((line, text.trim().to_string()));
            self.target = now;
        }
    }

    /// For a move of filament in this line.
    fn heats(&self, line: usize) -> Result<(), CompleteError> {
        let why = match (self.target, &self.since) {
            (Value::Known(celsius), _) if celsius > 0.0 => return Ok(()),
            (Value::Known(celsius), Some((since, text))) => format!(
                "at line {line} of the file its target is {} °C, since line {since}, `{text}`",
                num(celsius)
            ),
            (Value::Unknown(reason), Some((since, text))) => format!(
                "at line {line} of the file its target is unknown, since line {since}, `{text}` ({reason})"
            ),
            (_, None) => format!("no command before line {line} of the file sets its target"),
        };
        Err(CompleteError::NoNozzleTemperature(why))
    }
}

/// Reads the file as the firmware does and compares the moves of `design_lines` (1-based, both included) with the
/// segments of the toolpath: the kind, each end coordinate, the filament, the feedrate, the start where it is
/// known, and of an arc the direction, the centre and whether it goes round. At each of them the nozzle target and
/// the fan are those that the segment states, as the file has them: the temperature with 6 decimals, the fan in 255
/// parts. The tool that it states is the active one. Of these moves everything has to be known but the start of the
/// first, and before that each axis is homed. After them the modes, the offsets and the factors have to be what they
/// were before, for the end sequence relies on them.
///
/// # Errors
///
/// [`CompleteError::ReadBack`] for the first difference, [`CompleteError::Refused`] for a command anywhere that the
/// firmware refuses or that ends the print while commands follow, [`CompleteError::NotHomed`],
/// [`CompleteError::NoNozzleTemperature`] if no nozzle target above 0 is known at the first of these moves that pushes
/// or pulls filament, or at a later one that pushes it,
/// [`CompleteError::Empty`] if nothing prints, [`CompleteError::Firmware`], and [`CompleteError::Emit`] also for a
/// segment with another orientation than (0, 0, 1).
pub fn read_back(
    lines: &[String],
    flavor: FirmwareFlavor,
    toolpath: &Toolpath,
    design_lines: (usize, usize),
) -> Result<(Vec<FileMove>, FileFacts), CompleteError> {
    let firmware = firmware(flavor)?;
    upright(toolpath)?;
    let mut machine = Machine::start(Some(firmware));
    let (first, last) = design_lines;
    if first == 0 || first > lines.len() || last > lines.len() {
        let what = format!("the file has {} lines and no such one", lines.len());
        return Err(read_otherwise(last, what));
    }
    let mut wanted = Vec::new().into_iter();
    let mut ended: Option<(usize, Stop)> = None;
    let mut before = machine.state().clone();
    // Since which line each of them is not as the design found it.
    let mut changed = [None; 13];
    let (mut before_first, mut homed) = (true, [false; 3]);
    let mut moves = Vec::new();
    let mut printed = Printed::default();
    let (mut nozzle, mut filament_moved) = (Nozzle::of(machine.state()), false);
    for (line, text) in (1..).zip(lines) {
        if text.contains(['\n', '\r']) {
            let what = "it holds a line break or a carriage return, so firmware may read two lines";
            return Err(read_otherwise(line, what.to_string()));
        }
        if line == first {
            let at = [Field::X, Field::Y, Field::Z].map(|axis| known(machine.state().number(axis)));
            wanted = moves_of(toolpath, at)?.into_iter();
            before = machine.state().clone();
        }
        let (step, _) = machine.line(text);
        nozzle.follow(line, text, machine.state());
        if let Some(word) = step.refused.first() {
            let word = format!("no number behind {word}");
            return Err(CompleteError::Refused { line, word });
        }
        let unheard = match (ended, machine.state().stopped) {
            (Some(_), _) => !read(text, firmware).commands.is_empty(),
            (None, Value::Known(Some(stop))) => {
                ended = Some((line, stop));
                !matches!(stop, Stop::Told(_)) || goes_on(text, firmware)
            }
            _ => false,
        };
        if let (true, Some((line, stop))) = (unheard, ended) {
            let word = match stop {
                Stop::Told(why) => {
                    format!("it ends the print ({why}), and the commands after it never run")
                }
                fault => fault.to_string(),
            };
            return Err(CompleteError::Refused { line, word });
        }
        for one in &step.moves {
            if (first..=last).contains(&line) {
                let fan = machine.state().number(Field::Fan);
                let otherwise = |what| read_otherwise(line, what);
                compare(one, fan, wanted.next(), before_first, firmware).map_err(otherwise)?;
                if before_first && homed != [true; 3] {
                    let not_homed = AXES.into_iter().zip(homed).filter(|(_, homed)| !homed);
                    let axes = not_homed.map(|(axis, _)| axis).collect();
                    return Err(CompleteError::NotHomed(axes));
                }
                // A print may end with a retraction from a nozzle that the design has turned off.
                let (pushes, moves) =
                    known(one.filament).map_or((true, true), |e| (e > 0.0, e != 0.0));
                if pushes || moves && !filament_moved {
                    nozzle.heats(line)?;
                }
                filament_moved = filament_moved || moves;
                printed.add(one).map_err(otherwise)?;
                before_first = false;
            }
            moves.push(FileMove {
                line,
                start: one.start.map(known),
                end: one.end.map(known),
                filament: known(one.filament),
                feedrate: known(one.feedrate),
                turn: one.turn.map(|turn| FileTurn {
                    clockwise: turn.clockwise,
                    to_centre: turn.to_centre.map(known),
                }),
            });
        }
        // A line below `if` may not run.
        if before_first && machine.state().block.is_none() {
            homed = both(homed, homes(text, firmware));
        }
        if (first..=last).contains(&line) {
            let now = left_behind(&before, machine.state());
            for (since, (_, change)) in changed.iter_mut().zip(&now) {
                *since = change.as_ref().and(since.or(Some(line)));
            }
            let earliest = changed
                .iter()
                .zip(&now)
                .filter_map(|(since, (name, change))| Some(((*since)?, name, change.as_ref()?)));
            if let (true, Some((since, name, change))) =
                (line == last, earliest.min_by_key(|(since, ..)| *since))
            {
                // What is unknown has no command that surely brings it back.
                let advice = match change {
                    Change::Another => "Take it back at the end of the design",
                    Change::Lost(_) => "Remove the command, or move it out of the design",
                };
                let what = format!(
                    "after this line of the design {name} {change}, and it stays so, but the end sequence is written for what \
                     the design found. {advice}"
                );
                return Err(read_otherwise(since, what));
            }
        }
    }
    let missing = wanted.len();
    if missing > 0 {
        let what = format!("the last {missing} moves of the design are not in the file");
        return Err(read_otherwise(last, what));
    }
    let extents = printed.extents.ok_or(CompleteError::Empty)?;
    let facts = FileFacts {
        printed_length: printed.length,
        filament: printed.filament,
        extents,
    };
    Ok((moves, facts))
}

fn firmware(flavor: FirmwareFlavor) -> Result<Firmware, CompleteError> {
    match flavor {
        FirmwareFlavor::Klipper => Ok(Firmware::Klipper),
        FirmwareFlavor::Marlin => Ok(Firmware::Marlin),
        FirmwareFlavor::Duet => Ok(Firmware::RepRapFirmware),
        other => Err(CompleteError::Firmware(format!(
            "{other:?} is not the firmware of a printer that Dry knows"
        ))),
    }
}

/// Whether a command stands behind the one that ends the print, on the same line.
fn goes_on(text: &str, firmware: Firmware) -> bool {
    let commands = read(text, firmware).commands;
    let ends = commands.iter().position(|command| {
        let mut events = command.events.iter();
        events.any(|one| one.when.is_empty() && matches!(one.event, Event::Stop(_)))
    });
    ends.map_or(commands.len() > 1, |at| at + 1 < commands.len())
}

/// The axes that a line homes, if it runs.
fn homes(text: &str, firmware: Firmware) -> [bool; 3] {
    let commands = read(text, firmware).commands;
    let events = commands.iter().flat_map(|command| &command.events);
    let sure = events.filter(|one| one.when.is_empty());
    sure.fold([false; 3], |homed, one| match one.event {
        Event::Home(axes) => both(homed, axes),
        _ => homed,
    })
}

fn both(a: [bool; 3], b: [bool; 3]) -> [bool; 3] {
    [0, 1, 2].map(|axis| a[axis] || b[axis])
}

/// The file has three axes, so no segment may have another orientation than theirs.
fn upright(toolpath: &Toolpath) -> Result<(), CompleteError> {
    for (n, segment) in toolpath.segments.iter().enumerate() {
        if let Some([i, j, k]) = segment.orientation.filter(|of| *of != [0.0, 0.0, 1.0]) {
            return Err(CompleteError::Emit(format!(
                "segment {n} of the design has the orientation ({i}, {j}, {k}), and the file has three axes, so only \
                 (0, 0, 1) fits"
            )));
        }
    }
    Ok(())
}

enum Change {
    Another,
    Lost(&'static str),
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Another => f.write_str("is another one"),
            Self::Lost(reason) => write!(f, "is not known: {reason}"),
        }
    }
}

/// What the end sequence relies on and a design may not leave changed: the modes, the offsets and the factors. Each with
/// what became of it `now`, if it is not as it was `before`. The place of the head, `E`, the feedrate, the temperatures, the
/// fan and the tool are for the design to change.
fn left_behind(before: &State, now: &State) -> [(&'static str, Option<Change>); 13] {
    fn change<T: PartialEq>(before: Value<T>, now: Value<T>) -> Option<Change> {
        match now {
            Value::Unknown(reason) if before.is_known() => Some(Change::Lost(reason)),
            Value::Known(_) if before != now => Some(Change::Another),
            _ => None,
        }
    }
    let number = |field| change(before.number(field), now.number(field));
    let tools = before.flow.tools.iter().chain(&now.flow.tools);
    let flow = tools
        .map(|(tool, _)| change(before.flow.get(*tool), now.flow.get(*tool)))
        .fold(change(before.flow.every, now.flow.every), Option::or);
    [
        (
            "the mode of the coordinates",
            change(before.distance, now.distance),
        ),
        ("the mode of `E`", change(before.e_mode, now.e_mode)),
        ("the meaning of `F`", change(before.f_mode, now.f_mode)),
        ("the units", number(Field::Units)),
        ("the plane of arcs", change(before.plane, now.plane)),
        ("the offset of X", number(Field::Ox)),
        ("the offset of Y", number(Field::Oy)),
        ("the offset of Z", number(Field::Oz)),
        ("the offset of X that homing keeps", number(Field::Hx)),
        ("the offset of Y that homing keeps", number(Field::Hy)),
        ("the offset of Z that homing keeps", number(Field::Hz)),
        ("the speed factor", number(Field::Speed)),
        ("the flow factor", flow),
    ]
}

/// The lines of a procedure, also where an entry of its list holds several. `None` if no command is among them.
fn procedure(of: &Option<GcodeProcedure>, firmware: Firmware) -> Option<Vec<String>> {
    let split = |entry: String| match entry.contains('\n') {
        true => GcodeProcedure::Single(entry).to_lines(),
        false => vec![entry],
    };
    let entries = of.as_ref()?.to_lines();
    let lines: Vec<_> = entries.into_iter().flat_map(split).collect();
    let command = |line: &String| !read(line, firmware).commands.is_empty();
    lines.iter().any(command).then_some(lines)
}

fn read_otherwise(line: usize, what: String) -> CompleteError {
    CompleteError::ReadBack { line, what }
}

fn known(value: Value<f64>) -> Option<f64> {
    match value {
        Value::Known(value) => Some(value),
        Value::Unknown(_) => None,
    }
}

/// The number that a reader gets for this one.
fn written(number: f64) -> f64 {
    num(number).parse().unwrap_or(number)
}

/// Whether the file says this number. Half way between two written ones the difference may be a hair above the rounding.
fn agrees(read: f64, number: f64) -> bool {
    (read - number).abs() <= ROUNDING || read == written(number)
}

/// A move that the toolpath makes. `None`: the toolpath does not say.
struct Wanted {
    start: [Option<f64>; 3],
    end: [Option<f64>; 3],
    filament: f64,
    feedrate: f64,
    /// Of an arc: whether it is clockwise, and its centre.
    turn: Option<(bool, [f64; 2])>,
    temperature: Option<f64>,
    fan: Option<f64>,
    tool: Option<u32>,
}

/// The segments that move the head or push filament, where the head stands `at` before the first. The numbers decide as
/// they are written: a segment that rounds to no move is none, whether it has a line in the file or not.
fn moves_of(toolpath: &Toolpath, at: [Option<f64>; 3]) -> Result<Vec<Wanted>, CompleteError> {
    let (mut at, mut stated) = (at, [None; 3]);
    let mut moves = Vec::new();
    for segment in SplineFlatteningIterator::new(toolpath.segments.iter().cloned().map(Ok)) {
        let segment = segment.map_err(|error| CompleteError::Emit(error.to_string()))?;
        if matches!(segment.kind, SegmentKind::ManualGcode | SegmentKind::Dwell) {
            continue;
        }
        for (stated, start) in stated.iter_mut().zip(segment.start) {
            *stated = start.map(|start| start.value()).or(*stated);
        }
        let start = stated;
        let mut goes = false;
        for (axis, end) in segment.end.iter().enumerate() {
            if let Some(end) = end {
                let to = Some(written(end.value()));
                goes = goes || at[axis] != to;
                at[axis] = to;
                stated[axis] = Some(end.value());
            }
        }
        let centre = segment.centre.filter(|_| segment.kind == SegmentKind::Arc);
        let turn = centre.map(|centre| (segment.clockwise, centre.map(|at| at.value())));
        let filament = segment.filament.value();
        if goes || turn.is_some() || written(filament) != 0.0 {
            moves.push(Wanted {
                start,
                end: stated,
                filament,
                feedrate: segment.speed.value(),
                turn,
                temperature: segment.temperature,
                fan: segment.fan,
                tool: segment.tool,
            });
        }
    }
    Ok(moves)
}

/// What is different or unknown in a move of the design, if anything is.
fn compare(
    read: &Move,
    fan: Value<f64>,
    wanted: Option<Wanted>,
    is_first: bool,
    firmware: Firmware,
) -> Result<(), String> {
    let no_tool = firmware == Firmware::RepRapFirmware && matches!(read.tool, Value::Unknown(_));
    let value = |name: &str, value: Value<f64>| match value {
        Value::Known(value) => Ok(value),
        Value::Unknown(reason) => Err(unknown(name, reason, no_tool)),
    };
    let same = |name: &str, read: f64, wanted: Option<f64>| match wanted {
        Some(wanted) if !agrees(read, wanted) => Err(format!(
            "{name} is {}, and the design says {}",
            num(read),
            num(wanted)
        )),
        _ => Ok(()),
    };
    let ends = AXES.map(|axis| format!("{axis} at the end of the move"));
    for (name, end) in ends.iter().zip(read.end) {
        value(name, end)?;
    }
    let filament = value("the filament of the move", read.filament)?;
    let feedrate = value("the feedrate of the move", read.feedrate)?;
    let Some(wanted) = wanted else {
        return Err("it moves, and the move is not in the design".to_string());
    };
    for (n, axis) in AXES.iter().enumerate() {
        let name = format!("{axis} at the start of the move");
        match read.start[n] {
            Value::Unknown(_) if is_first => {}
            start => same(&name, value(&name, start)?, wanted.start[n])?,
        }
        same(&ends[n], value(&ends[n], read.end[n])?, wanted.end[n])?;
    }
    same("the filament of the move", filament, Some(wanted.filament))?;
    same("the feedrate of the move", feedrate, Some(wanted.feedrate))?;
    if let Some(wanted) = wanted.tool {
        let active = match read.tool {
            Value::Known(Tool::Number(active)) if active == f64::from(wanted) => None,
            Value::Known(Tool::Number(active)) => Some(format!("tool {} is active", num(active))),
            Value::Known(Tool::None) => Some("no tool is active".to_string()),
            Value::Unknown(reason) => Some(format!("the active tool is not known: {reason}")),
        };
        if let Some(active) = active {
            return Err(format!(
                "the design asks for tool {wanted} at this move, and {active}. Dry writes no tool change (F34), so the \
                 start of the profile has to select the tool"
            ));
        }
    }
    if let Some(wanted) = wanted.temperature {
        let celsius = value("the nozzle temperature at the move", read.temperature)?;
        if celsius != written(wanted) {
            let whole = match firmware == Firmware::Marlin && celsius == written(wanted).trunc() {
                true => ", because Marlin reads whole degrees only",
                false => "",
            };
            return Err(format!(
                "the design asks for a nozzle of {} °C at this move, and the firmware takes {} °C from the file{whole}",
                num(wanted),
                num(celsius)
            ));
        }
    }
    if let Some(wanted) = wanted.fan {
        let (read, part) = (value("the fan at the move", fan)?, part_of_255(wanted));
        if read != part / 255.0 {
            let share = match firmware == Firmware::RepRapFirmware && part == 1.0 && read == 1.0 {
                true => ", because RepRapFirmware reads `S1` as full speed",
                false => "",
            };
            return Err(format!(
                "the design asks for a fan of {} (`S{}`) at this move, and the firmware takes {} from the file{share}",
                num(wanted),
                num(part),
                num(read)
            ));
        }
    }
    let (turn, (clockwise, centre)) = match (read.turn, wanted.turn) {
        (None, None) if read.kind == Kind::Line => return Ok(()),
        (Some(turn), Some(wanted)) => (turn, wanted),
        _ => return Err("one of the file and the design has an arc here, the other not".into()),
    };
    if turn.clockwise != clockwise {
        let way = |clockwise| {
            if clockwise {
                "clockwise"
            } else {
                "counter-clockwise"
            }
        };
        return Err(format!(
            "the arc is {}, and in the design {}",
            way(turn.clockwise),
            way(clockwise)
        ));
    }
    // The start and the end of the arc as seen from its centre.
    let (mut in_file, mut in_design) = ([[0.0; 2]; 2], [[0.0; 2]; 2]);
    for (n, axis) in AXES.iter().take(2).enumerate() {
        let name = format!("{axis} from the start of the arc to its centre");
        let to_centre = value(&name, turn.to_centre[n])?;
        let start = value(&format!("{axis} at the start of the arc"), read.start[n])?;
        let end = value(&ends[n], read.end[n])?;
        let (Some(from), Some(to)) = (wanted.start[n], wanted.end[n]) else {
            return Err(format!(
                "the design does not say in {axis} where the arc starts and ends"
            ));
        };
        same(&name, to_centre, Some(centre[n] - from))?;
        // In this order the ends of a whole circle stay the same numbers.
        (in_file[0][n], in_file[1][n]) = (-to_centre, (end - start) - to_centre);
        (in_design[0][n], in_design[1][n]) = (from - centre[n], to - centre[n]);
    }
    // Everything above agrees also if the ends are so close that rounding them makes a whole turn of nothing.
    let [in_file, in_design] = [in_file, in_design].map(|arc| sweep(arc, clockwise));
    if (in_file - in_design).abs() > PI {
        let (whole, nothing) = match in_file > in_design {
            true => ("file", "design"),
            false => ("design", "file"),
        };
        return Err(format!(
            "the arc is a whole circle in the {whole}, and in the {nothing} it has almost no length: its start and its end \
             are so close together that writing them with 6 decimals decides it"
        ));
    }
    Ok(())
}

/// How far an arc turns between two places seen from its centre. The same place makes a whole circle, as for the resolver
/// and the firmware.
fn sweep([start, end]: [[f64; 2]; 2], clockwise: bool) -> f64 {
    let [from, to] = [start, end].map(|[x, y]| libm::atan2(y, x));
    match (if clockwise { from - to } else { to - from }) % TAU {
        swept if swept <= 0.0 => swept + TAU,
        swept => swept,
    }
}

fn unknown(name: &str, reason: &str, no_tool: bool) -> String {
    let tool = match no_tool {
        true => ". A tool is selected with `T0`, before the axes are homed",
        false => "",
    };
    format!(
        "{name} is not known: {reason}. Dry writes a file only if it knows where each move ends, what it pushes and how fast \
         it is, so state what is missing with a plain command before this line{tool}"
    )
}

/// What the moves of the design add up to.
#[derive(Default)]
struct Printed {
    length: f64,
    filament: f64,
    extents: Option<[[f64; 2]; 3]>,
}

impl Printed {
    /// [`compare`] accepted the move, so only its start can be unknown.
    fn add(&mut self, one: &Move) -> Result<(), String> {
        let (Some(filament), [Some(x), Some(y), Some(z)]) =
            (known(one.filament), one.end.map(known))
        else {
            return Err("its end or its filament is not known".to_string());
        };
        self.filament += filament;
        let end = [x, y, z];
        if !prints(one) {
            return Ok(());
        }
        let [Some(x), Some(y), Some(z)] = one.start.map(known) else {
            return Err("it prints, and nobody knows from where".to_string());
        };
        let start = [x, y, z];
        let mut points = vec![start, end];
        let plane = match one.turn.map(|turn| turn.to_centre.map(known)) {
            None => libm::hypot(end[0] - start[0], end[1] - start[1]),
            Some([Some(i), Some(j)]) => {
                let (length, curve) =
                    arc(start, end, [i, j], one.turn.is_some_and(|t| t.clockwise));
                points.extend(curve.map(|[x, y]| [x, y, start[2]]));
                length
            }
            Some(_) => return Err("the centre of the arc is not known".to_string()),
        };
        self.length += libm::hypot(plane, end[2] - start[2]);
        for point in points {
            let extents = self.extents.get_or_insert(point.map(|at| [at, at]));
            for (range, at) in extents.iter_mut().zip(point) {
                *range = [range[0].min(at), range[1].max(at)];
            }
        }
        Ok(())
    }
}

/// The length of an arc in its plane, and where it is furthest along X and Y.
fn arc(
    start: [f64; 3],
    end: [f64; 3],
    [i, j]: [f64; 2],
    clockwise: bool,
) -> (f64, impl Iterator<Item = [f64; 2]>) {
    let (centre, radius) = ([start[0] + i, start[1] + j], libm::hypot(i, j));
    let from = libm::atan2(-j, -i);
    let turned = move |to: f64| (if clockwise { from - to } else { to - from }).rem_euclid(TAU);
    let seen = [[-i, -j], [end[0] - start[0] - i, end[1] - start[1] - j]];
    let sweep = sweep(seen, clockwise);
    let sides = [
        (0.0, [1.0, 0.0]),
        (1.0, [0.0, 1.0]),
        (2.0, [-1.0, 0.0]),
        (3.0, [0.0, -1.0]),
    ];
    let passed = sides
        .into_iter()
        .filter(move |(quarter, _)| turned(quarter * FRAC_PI_2) <= sweep)
        .map(move |(_, [x, y])| [centre[0] + radius * x, centre[1] + radius * y]);
    (radius * sweep, passed)
}
