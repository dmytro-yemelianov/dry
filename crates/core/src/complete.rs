//! A complete file for a printer: the start sequence of the profile, the modes, the motion of the design, the end
//! sequence. Whatever is written is read back through the machine state ([`crate::machine`]) before anyone gets it, so
//! what a firmware makes of the file is known to be the design.
//!
//! The channels of the IR that the writer leaves out (temperature, fan, tool, orientation) are not in the file either.

use crate::emit::{
    emit_stream, format_number as num, EmitParams, FirmwareFlavor, SplineFlatteningIterator,
};
use crate::ir::{SegmentKind, Toolpath};
use crate::machine::{read, Event, Field, Firmware, Kind, Machine, Move, State, Stop, Value};
use crate::profile::{GcodeProcedure, Profile};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::fmt;

/// The writer rounds to 6 decimals, so a number of the file is this close to the one of the IR.
const ROUNDING: f64 = 0.0000005;
/// What the numbers of the writer are written in.
const MODES: [&str; 3] = ["G90", "G21", "M83"];
const BEFORE: &str = "; design motion, written by Dry";
const AFTER: &str = "; end of design motion";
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
}

/// A move prints if it pushes filament and the head moves. `filament` is of all moves, so a prime in place counts and a
/// retraction counts against it. `extents` are of the moves that print: `[[x lo, x hi], [y lo, y hi], [z lo, z hi]]`.
#[derive(Debug, Clone, PartialEq)]
pub struct FileFacts {
    pub printed_length: f64,
    pub filament: f64,
    pub extents: [[f64; 2]; 3],
    /// Nozzle temperature in °C at the first move that prints. `None`: nobody knows it.
    pub nozzle: Option<f64>,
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
    let motion = emit_stream(toolpath.segments.iter().cloned().map(Ok), &params)
        .map_err(|error| CompleteError::Emit(error.to_string()))?;

    let mut lines = start;
    lines.extend(MODES.iter().chain(&[BEFORE]).map(|line| line.to_string()));
    let first = lines.len() + 1;
    lines.extend(motion);
    let design_lines = (first, lines.len());
    lines.push(AFTER.to_string());
    lines.extend(end);

    let (moves, facts) = read_back(&lines, flavor, toolpath, design_lines)?;
    Ok(CompleteFile {
        lines,
        design_lines,
        moves,
        facts,
    })
}

/// Reads the file as the firmware does and compares the moves of `design_lines` (1-based, both included) with the
/// segments of the toolpath: the kind, each end coordinate, the filament, the feedrate, the start where it is known, and of an
/// arc the direction, the centre and whether it goes round. Of these moves everything has to be known but the start of the
/// first. After them the modes, the offsets and the factors have to be what they were before, for the end sequence relies on
/// them.
///
/// # Errors
///
/// [`CompleteError::ReadBack`] for the first difference, [`CompleteError::Refused`] for a command anywhere that the
/// firmware refuses or that ends the print while commands follow,
/// [`CompleteError::Empty`] if nothing prints, [`CompleteError::Firmware`] and [`CompleteError::Emit`].
pub fn read_back(
    lines: &[String],
    flavor: FirmwareFlavor,
    toolpath: &Toolpath,
    design_lines: (usize, usize),
) -> Result<(Vec<FileMove>, FileFacts), CompleteError> {
    let firmware = firmware(flavor)?;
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
    let mut before_first = true;
    let mut moves = Vec::new();
    let mut printed = Printed::default();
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
                compare(one, wanted.next(), before_first, firmware)
                    .and_then(|()| printed.add(one))
                    .map_err(|what| read_otherwise(line, what))?;
                before_first = false;
            }
            moves.push(FileMove {
                line,
                start: one.start.map(known),
                end: one.end.map(known),
                filament: known(one.filament),
                feedrate: known(one.feedrate),
            });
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
                let what = format!(
                    "after this line of the design {name} {change}, and it stays so, but the end sequence is written for what \
                     the design found. Take it back at the end of the design"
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
        nozzle: printed.nozzle,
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

/// What the end sequence relies on and a design may not leave changed: the modes, the offsets and the factors. Each with
/// what is wrong with it `now`, if it is not as it was `before`. The place of the head, `E`, the feedrate, the temperatures, the
/// fan and the tool are for the design to change.
fn left_behind(before: &State, now: &State) -> [(&'static str, Option<String>); 13] {
    fn change<T: PartialEq>(before: Value<T>, now: Value<T>) -> Option<String> {
        match now {
            Value::Unknown(reason) if before.is_known() => Some(format!("is not known: {reason}")),
            Value::Known(_) if before != now => Some("is another one".to_string()),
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
            });
        }
    }
    Ok(moves)
}

/// What is different or unknown in a move of the design, if anything is.
fn compare(
    read: &Move,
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
    nozzle: Option<f64>,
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
        if filament <= 0.0 || (one.turn.is_none() && one.start == one.end) {
            return Ok(());
        }
        let [Some(x), Some(y), Some(z)] = one.start.map(known) else {
            return Err("it prints, and nobody knows from where".to_string());
        };
        let start = [x, y, z];
        if self.extents.is_none() {
            self.nozzle = known(one.temperature);
        }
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
