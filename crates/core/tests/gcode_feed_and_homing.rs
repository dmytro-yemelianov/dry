//! A source `G1`/`G2`/`G3` never becomes a rapid, and a rewritten program reaches the same places as
//! its source whatever the preserved lines in between do to the machine.
//!
//! The second half is checked by [`Machine`], a small modal interpreter written for this file. It
//! shares no code with `dry_core`: an importer and an emitter that agree with each other about a wrong
//! position would otherwise agree here too. It is also adversarial. A preserved line whose effect
//! cannot be known from the file (a macro, a tool change, homing) moves the simulated machine to an
//! arbitrary place, so a rewrite that relies on where the machine was before such a line lands
//! somewhere else and fails.

use dry_core::{
    apply_gated, emit_stream, import_gcode, import_gcode_with_map, Contracts, EmitParams,
    FirmwareFlavor, GcodeImportParams, OptimizeMode, Toolpath,
};
use std::path::PathBuf;

// ---------------------------------------------------------------------------------------------
// The independent interpreter.
// ---------------------------------------------------------------------------------------------

/// How a controller reads what the dialects disagree about. A rewrite must hold on all of them.
#[derive(Debug, Clone, Copy)]
struct Controller {
    /// RS-274: axis words move whatever else is on the line, and `G70` is inches. Otherwise a printer:
    /// the axis words of `G90 X10` belong to a command that ignores them.
    cnc: bool,
    /// Whether homing, tool changes and unknown commands move the machine and touch `E` and `F`.
    disturbs: bool,
    /// Whether a `G92` without words zeroes every axis.
    bare_g92_zeroes: bool,
    /// RepRapFirmware: a relative `E` leaves the extruder coordinate where it is.
    e_rests: bool,
}

const CONTROLLERS: [Controller; 7] = [
    Controller {
        cnc: true,
        disturbs: true,
        bare_g92_zeroes: false,
        e_rests: false,
    },
    Controller {
        cnc: true,
        disturbs: false,
        bare_g92_zeroes: false,
        e_rests: false,
    },
    Controller {
        cnc: false,
        disturbs: true,
        bare_g92_zeroes: true,
        e_rests: false,
    },
    Controller {
        cnc: false,
        disturbs: false,
        bare_g92_zeroes: true,
        e_rests: false,
    },
    Controller {
        cnc: false,
        disturbs: false,
        bare_g92_zeroes: false,
        e_rests: false,
    },
    Controller {
        cnc: false,
        disturbs: true,
        bare_g92_zeroes: false,
        e_rests: true,
    },
    Controller {
        cnc: false,
        disturbs: false,
        bare_g92_zeroes: false,
        e_rests: true,
    },
];

/// The modal condition a move runs in, all of which must survive a rewrite.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Condition {
    spindle: (i32, f64),
    coolant: i32,
    /// 93, 94 or 95.
    feed_mode: i32,
    /// `G41`/`G42` is on.
    compensated: bool,
    /// The controller stopped: LinuxCNC refuses `G20`/`G21` under cutter compensation.
    alarm: bool,
}

/// What a copied line finds: the machine as it is when the line runs.
#[derive(Debug, Clone, PartialEq)]
struct Mark {
    line: String,
    at: [f64; 3],
    feed: Option<f64>,
    flow: f64,
    modes: (bool, bool, bool),
    /// Moves made before this line.
    events: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct Event {
    line: usize,
    /// Machine coordinates before and after, in millimetres.
    from: [f64; 3],
    to: [f64; 3],
    rapid: bool,
    /// `(clockwise, plane, centre offsets, absolute centre)` for an arc.
    arc: Option<(bool, i32, [f64; 3], bool)>,
    /// `(code, depth, retract)` for one hole of a canned cycle.
    cycle: Option<(i32, f64, f64)>,
    extruded: f64,
    feed: Option<f64>,
    condition: Condition,
}

struct Machine {
    controller: Controller,
    /// Position in the active work frame; `offset` maps it to machine coordinates.
    pos: [f64; 3],
    offset: [f64; 3],
    e: f64,
    flow: f64,
    feed: Option<f64>,
    inches: bool,
    relative: bool,
    relative_e: bool,
    /// 0 to 3, a cycle's code, or -1 after `G80`.
    motion: i32,
    plane: i32,
    absolute_centres: bool,
    depth: f64,
    retract: f64,
    condition: Condition,
    /// How many unknowable lines have run, which seeds the next arbitrary place.
    upheavals: u32,
    marks: Vec<Mark>,
}

/// Which line runs after this one.
enum Next {
    Line,
    /// Call the block after label `N` or `O`.
    Call(char, i64),
    Return,
    End,
}

impl Machine {
    fn new(controller: Controller) -> Self {
        Machine {
            controller,
            pos: [1.0, 2.0, 3.0],
            offset: [0.0; 3],
            e: 0.0,
            flow: 1.0,
            feed: None,
            inches: false,
            relative: false,
            relative_e: false,
            motion: 1,
            plane: 17,
            absolute_centres: false,
            depth: 0.0,
            retract: 0.0,
            condition: Condition {
                spindle: (5, 0.0),
                coolant: 9,
                feed_mode: 94,
                compensated: false,
                alarm: false,
            },
            upheavals: 0,
            marks: Vec::new(),
        }
    }

    fn arbitrary_position(&mut self) {
        if self.controller.disturbs {
            self.upheavals += 1;
            let k = f64::from(self.upheavals);
            self.pos = [11.0 + k * 0.37, 23.0 + k * 0.53, 31.0 + k * 0.71];
        }
    }

    fn upheaval(&mut self) {
        self.arbitrary_position();
        if self.controller.disturbs {
            let k = f64::from(self.upheavals);
            self.feed = Some(777.0 + k);
            self.e = 1000.0 + k;
        }
    }

    fn words(line: &str) -> Vec<(char, Option<f64>)> {
        let code = line.split(';').next().unwrap_or("");
        let mut out = Vec::new();
        let bytes: Vec<char> = code.chars().collect();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            i += 1;
            if !c.is_ascii_alphabetic() {
                continue;
            }
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || "+-.".contains(bytes[i])) {
                i += 1;
            }
            let text: String = bytes[start..i].iter().collect();
            out.push((c.to_ascii_uppercase(), text.parse().ok()));
        }
        out
    }

    /// The line without its `( )` comments. An open one, or one inside another, stops a mill or is read
    /// as something else, so the interpreter obeys what is in it.
    fn without_comments(line: &str) -> String {
        let mut out = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == ';' {
                break;
            }
            let rest = chars.as_str();
            if c == '(' {
                match rest.split_once(')') {
                    Some((text, after)) if !text.contains('(') => {
                        out.push(' ');
                        chars = after.chars();
                    }
                    _ => return out + &rest.replace(';', " "),
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    fn run(self, program: &[String]) -> Vec<Event> {
        self.trace(program).0
    }

    /// Runs the program, following calls and jumps. Every line with a comment leaves a mark.
    fn trace(mut self, program: &[String]) -> (Vec<Event>, Vec<Mark>) {
        let mut events = Vec::new();
        let mut returns = Vec::new();
        let mut index = 0;
        // Firmware of a printer has no such comments, but a program without `E` is not for a printer.
        let text = program;
        let mut program: Vec<String> = text.iter().map(|l| Self::without_comments(l)).collect();
        let prints = |line: &String| {
            Self::words(line)
                .iter()
                .any(|w| w.0 == 'E' && w.1.is_some())
        };
        if !self.controller.cnc && program.iter().any(prints) {
            program = text.to_vec();
        }
        // A program that loops for ever loops the same way before and after.
        for _ in 0..10 * program.len() {
            let Some(line) = program.get(index) else {
                break;
            };
            if text[index].contains(';') {
                self.mark(&text[index], events.len());
            }
            let next = if self.controller.cnc {
                Self::control(line)
            } else {
                Next::Line
            };
            index += 1;
            match next {
                Next::Line => self.step(index, line, &mut events),
                Next::End => break,
                Next::Return => match returns.pop() {
                    Some(line) => index = line,
                    None => break,
                },
                Next::Call(letter, label) => {
                    let target = program.iter().position(|line| {
                        Self::words(line).first() == Some(&(letter, Some(label as f64)))
                    });
                    match target {
                        Some(target) => {
                            returns.push(index);
                            index = target;
                        }
                        None => self.upheaval(),
                    }
                }
            }
        }
        self.mark("end", events.len());
        (events, self.marks)
    }

    fn mark(&mut self, line: &str, events: usize) {
        self.marks.push(Mark {
            line: line.to_string(),
            at: self.machine_position(),
            feed: self.feed,
            flow: self.flow,
            modes: (self.inches, self.relative, self.relative_e),
            events,
        });
    }

    fn control(line: &str) -> Next {
        let words = Self::words(line);
        let value = |letter: char| words.iter().find(|(l, _)| *l == letter).and_then(|w| w.1);
        let label = value('P').unwrap_or(-1.0) as i64;
        match words.iter().find(|(l, _)| *l == 'M').and_then(|w| w.1) {
            Some(97.0) => Next::Call('N', label),
            Some(98.0) => Next::Call('O', label),
            Some(99.0) => Next::Return,
            Some(30.0) => Next::End,
            _ => Next::Line,
        }
    }

    fn step(&mut self, number: usize, line: &str, events: &mut Vec<Event>) {
        let words = Self::words(line);
        let value = |letter: char| {
            words
                .iter()
                .rev()
                .find(|(l, _)| *l == letter)
                .and_then(|(_, v)| *v)
        };
        let Some(&(first, _)) = words.iter().find(|(l, _)| *l != 'N') else {
            return;
        };

        let mut motion_word = false;
        let mut dwell = false;
        let mut homing = false;
        let mut frame_change = false;
        let mut machine_frame = false;
        let mut origin = false;
        let mut firmware = false;
        let mut unknown = false;
        if matches!(
            words.iter().find(|w| w.0 != 'N'),
            Some(('M', Some(117.0 | 118.0)))
        ) {
            return; // the rest is a message
        }
        for &(letter, code) in &words {
            // Tenths, so that `G38.2` and `G91.1` are codes of their own.
            let tenths = code.map_or(-1, |code| (code * 10.0).round() as i32);
            match (letter, tenths) {
                ('G', 0 | 10 | 20 | 30) => {
                    self.motion = tenths / 10;
                    motion_word = true;
                }
                ('G', 40) => dwell = true,
                ('G', 170 | 180 | 190) => self.plane = tenths / 10,
                ('G', 200 | 210) => {
                    self.inches = tenths == 200;
                    self.condition.alarm |= self.controller.cnc && self.condition.compensated;
                }
                ('G', 400..=420) if self.controller.cnc => {
                    self.condition.compensated = tenths > 400;
                }
                ('G', 700 | 710) if self.controller.cnc => self.inches = tenths == 700,
                ('G', 900 | 910) => self.relative = tenths == 910,
                ('G', 901 | 911) => self.absolute_centres = tenths == 901,
                ('G', 930 | 940 | 950) => {
                    self.condition.feed_mode = tenths / 10;
                    self.feed = None;
                }
                ('G', 400 | 610 | 640) => {}
                ('G', 730 | 810..=890) if self.controller.cnc => {
                    self.motion = tenths / 10;
                    motion_word = true;
                }
                ('G', 800) => self.motion = -1,
                ('G', 280) => homing = true,
                ('G', 530) => machine_frame = true,
                ('G', 540 | 550) => frame_change = true,
                ('G', 920) => origin = true,
                ('M', 30 | 40 | 50) => {
                    self.condition.spindle = (tenths / 10, value('S').unwrap_or(0.0))
                }
                ('M', 70 | 80 | 90) => self.condition.coolant = tenths / 10,
                ('M', 820 | 830) => self.relative_e = tenths == 830,
                ('M', 2210) if value('S').is_some() && value('T').is_none() => {
                    self.flow = value('S').unwrap() / 100.0;
                    firmware = true;
                }
                // Settings and messages whose parameters are their own.
                ('M', 1400 | 1900 | 730 | 2200 | 4000 | 1050 | 1150) => {}
                ('M', 1040 | 1060 | 1070 | 1090 | 2010 | 2030 | 2040 | 2050 | 9000) => {
                    firmware = true;
                }
                ('T', _) if firmware => {}
                // A mill still obeys the modes on such a line; a printer may take them for text.
                ('G' | 'M' | 'T', _) if self.controller.cnc => unknown = true,
                ('G' | 'M' | 'T', _) => {
                    self.upheaval();
                    return;
                }
                _ => {}
            }
        }
        if unknown {
            self.upheaval();
        }
        if firmware || unknown {
            return;
        }
        let scale = if self.inches { 25.4 } else { 1.0 };
        if let Some(feed) = value('F') {
            self.feed = Some(feed * scale);
        } else if self.condition.feed_mode == 93 {
            self.feed = None;
        }
        if frame_change {
            // A work offset nobody in the file states.
            self.offset = [100.0, 200.0, 300.0];
            self.arbitrary_position();
            return;
        }
        if homing {
            self.arbitrary_position();
            return;
        }
        let axes = ['X', 'Y', 'Z'];
        if origin {
            let bare = !axes.iter().any(|l| value(*l).is_some()) && value('E').is_none();
            let zero = (bare && self.controller.bare_g92_zeroes).then_some(0.0);
            for (axis, letter) in axes.into_iter().enumerate() {
                if let Some(v) = value(letter).or(zero) {
                    self.offset[axis] += self.pos[axis] - v * scale;
                    self.pos[axis] = v * scale;
                }
            }
            if let Some(v) = value('E').or(zero) {
                self.e = v * scale;
            }
            return;
        }
        if dwell || self.motion < 0 {
            return;
        }
        let modal = !matches!(first, 'G' | 'M' | 'T');
        if !(motion_word || modal || self.controller.cnc) {
            return;
        }
        if !['X', 'Y', 'Z', 'E', 'I', 'J', 'K']
            .into_iter()
            .any(|letter| value(letter).is_some())
        {
            return;
        }
        let from = self.machine_position();
        let cycle = self.motion > 3;
        for (axis, letter) in axes.into_iter().enumerate() {
            if let Some(v) = value(letter) {
                let v = v * scale;
                if cycle && axis == 2 {
                    self.depth = v;
                    continue;
                }
                self.pos[axis] = if machine_frame {
                    v - self.offset[axis]
                } else if self.relative {
                    self.pos[axis] + v
                } else {
                    v
                };
            }
        }
        if let (true, Some(r)) = (cycle, value('R')) {
            self.retract = r * scale;
        }
        let mut extruded = 0.0;
        if let Some(v) = value('E') {
            let v = v * scale;
            if self.relative_e {
                extruded = v;
                self.e += if self.controller.e_rests { 0.0 } else { v };
            } else {
                extruded = v - self.e;
                self.e = v;
            }
            if extruded > 0.0 {
                extruded *= self.flow;
            }
        }
        let arc = matches!(self.motion, 2 | 3).then(|| {
            (
                self.motion == 2,
                self.plane,
                ['I', 'J', 'K'].map(|l| value(l).unwrap_or(0.0) * scale),
                self.absolute_centres,
            )
        });
        let to = self.machine_position();
        // `152.39999999999998` and `152.4` are one place.
        let stays = from.iter().zip(to).all(|(a, b)| (a - b).abs() < 1e-9);
        if stays && extruded.abs() < 1e-9 && arc.is_none() && !cycle {
            return;
        }
        events.push(Event {
            line: number,
            from,
            to,
            rapid: self.motion == 0,
            arc,
            cycle: cycle.then_some((self.motion, self.depth, self.retract)),
            extruded,
            feed: self.feed,
            condition: self.condition,
        });
    }

    fn machine_position(&self) -> [f64; 3] {
        std::array::from_fn(|axis| self.pos[axis] + self.offset[axis])
    }
}

fn distance_to_chord(point: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
    let ap: [f64; 3] = std::array::from_fn(|k| point[k] - a[k]);
    let len2: f64 = ab.iter().map(|v| v * v).sum();
    let t = if len2 == 0.0 {
        0.0
    } else {
        (ab.iter().zip(ap).map(|(u, v)| u * v).sum::<f64>() / len2).clamp(0.0, 1.0)
    };
    (0..3)
        .map(|k| (ap[k] - t * ab[k]).powi(2))
        .sum::<f64>()
        .sqrt()
}

const POSITION_TOLERANCE_MM: f64 = 5e-6;

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| (a - b).abs() <= POSITION_TOLERANCE_MM)
}

/// Whether a move of `length` that extrudes `filament` lays down (or takes back) `rate` per millimetre.
/// Programs state `E` in steps of 1e-5 mm and positions in steps of 1e-3 mm, and a rewrite rounds once
/// more.
fn same_bead(filament: f64, length: f64, rate: f64) -> bool {
    // Converting inches leaves residues of 1e-14 mm.
    let signs = |v: f64| (v > 1e-9, v < -1e-9);
    signs(filament) == signs(rate)
        && (filament - rate * length).abs() <= 2.1e-5 + 2.1e-3 * rate.abs()
}

/// Compare two programs move by move. One rewritten move may cover several collinear source moves,
/// because `safe` merges them; every source endpoint must then lie on it.
fn same_motion(source: &[String], rewritten: &[String]) -> Result<usize, String> {
    let mut moves = 0;
    for controller in CONTROLLERS {
        moves = same_motion_on(controller, source, rewritten)
            .map_err(|difference| format!("{controller:?}: {difference}"))?;
    }
    Ok(moves)
}

fn same_motion_on(
    controller: Controller,
    source: &[String],
    rewritten: &[String],
) -> Result<usize, String> {
    let before = Machine::new(controller).run(source);
    let after = Machine::new(controller).run(rewritten);
    let mut next = before.iter();
    for got in &after {
        let mut extruded = 0.0;
        let mut covered = 0;
        let rate = got.extruded / distance(got.from, got.to);
        loop {
            let want = next
                .next()
                .ok_or_else(|| format!("rewritten move has no source move: {got:?}"))?;
            let describe = || format!("source {want:?}\nrewritten {got:?}");
            if covered == 0 && !close(want.from, got.from) {
                return Err(format!("different start\n{}", describe()));
            }
            if got.rapid && !want.rapid {
                return Err(format!("a feed move became a rapid\n{}", describe()));
            }
            // Printers have no rapid interpolation, so an extruding `G0` may be written as `G1`.
            if want.rapid && !got.rapid && want.extruded == 0.0 {
                return Err(format!("a rapid became a feed move\n{}", describe()));
            }
            match (want.feed, got.feed) {
                (Some(a), Some(b)) if (a - b).abs() <= 1e-3 => {}
                (None, None) => {}
                _ => return Err(format!("different feedrate\n{}", describe())),
            }
            if want.condition != got.condition || want.cycle != got.cycle {
                return Err(format!("different condition or cycle\n{}", describe()));
            }
            match (want.arc, got.arc) {
                (None, None) => {}
                (Some((cw, plane, centre, absolute)), Some((cw2, plane2, centre2, absolute2)))
                    if (cw, plane, absolute) == (cw2, plane2, absolute2)
                        && close(centre, centre2) => {}
                _ => return Err(format!("different arc\n{}", describe())),
            }
            if distance_to_chord(want.to, got.from, got.to) > POSITION_TOLERANCE_MM {
                return Err(format!("endpoint off the rewritten move\n{}", describe()));
            }
            // Not only the total: each source move keeps the filament it had.
            if rate.is_finite() && !same_bead(want.extruded, distance(want.from, want.to), rate) {
                return Err(format!("different filament per millimetre\n{}", describe()));
            }
            extruded += want.extruded;
            covered += 1;
            if close(want.to, got.to)
                && (extruded - got.extruded).abs() <= 1e-5 * f64::from(covered)
            {
                break;
            }
            if want.arc.is_some() || want.cycle.is_some() {
                return Err(format!(
                    "different arc endpoint or extrusion\n{}",
                    describe()
                ));
            }
        }
    }
    match next.next() {
        Some(lost) => Err(format!("the rewrite lost a move: {lost:?}")),
        None => Ok(after.len()),
    }
}

// ---------------------------------------------------------------------------------------------
// Drivers.
// ---------------------------------------------------------------------------------------------

fn params(flavor: FirmwareFlavor) -> EmitParams {
    EmitParams {
        flavor,
        ..EmitParams::default()
    }
}

fn lines(source: &str) -> Vec<String> {
    source.lines().map(str::to_owned).collect()
}

/// `rewrite-gcode --mode safe`.
fn rewrite_safe(source: &str, params: &EmitParams) -> Result<Vec<String>, String> {
    rewrite(source, params, OptimizeMode::Safe)
}

fn rewrite(source: &str, params: &EmitParams, mode: OptimizeMode) -> Result<Vec<String>, String> {
    let imported = import_gcode_with_map(
        source,
        &GcodeImportParams {
            line_width: Some(0.45),
            layer_height: Some(0.2),
            ..GcodeImportParams::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let spans: Vec<Toolpath> = imported
        .rewrite_spans()
        .into_iter()
        .map(|span| apply_gated(&span.toolpath, &Contracts::default(), mode, None).toolpath)
        .collect();
    imported
        .emit_source_preserving_spans(&spans, params)
        .map_err(|e| e.to_string())
}

fn assert_same_motion(source: &str, flavor: FirmwareFlavor) -> Vec<String> {
    let rewritten = rewrite_safe(source, &params(flavor)).expect("rewrite");
    if let Err(difference) = same_motion(&lines(source), &rewritten) {
        panic!(
            "{difference}\n--- source\n{source}\n--- rewritten\n{}",
            rewritten.join("\n")
        );
    }
    rewritten
}

fn emit(source: &str, params: &EmitParams) -> Vec<String> {
    let toolpath = import_gcode(source, &GcodeImportParams::default()).expect("import");
    emit_stream(toolpath.segments.into_iter().map(Ok), params).expect("emit")
}

// ---------------------------------------------------------------------------------------------
// Defect 1: feed moves stay feed moves.
// ---------------------------------------------------------------------------------------------

const MILL: &str = "G21 G90 G17\nG0 X0 Y0 Z5\nG1 Z-2 F100\nG1 X50 F400\nG0 Z5\n";

#[test]
fn an_imported_cut_is_emitted_as_a_cut() {
    for flavor in [
        FirmwareFlavor::Marlin,
        FirmwareFlavor::Klipper,
        FirmwareFlavor::Duet,
        FirmwareFlavor::Rs274,
        FirmwareFlavor::Haas,
        FirmwareFlavor::Siemens,
        FirmwareFlavor::Grbl,
    ] {
        let out = emit(MILL, &params(flavor));
        assert_eq!(out[1..3], ["G1 F100 Z-2", "G1 F400 X50"], "{flavor:?}");
        assert!(out[0].starts_with("G0 "), "{flavor:?}: {out:?}");
        assert_eq!(out[3], "G0 Z5", "{flavor:?}");
    }
}

#[test]
fn robot_and_cldata_targets_keep_the_feed_of_an_imported_cut() {
    let csv = emit(MILL, &params(FirmwareFlavor::IrbcamCsv)).join("\n");
    let rapids = csv.lines().filter(|l| l.ends_with(",-1.000000,0")).count();
    assert_eq!((csv.lines().count(), rapids), (5, 2), "{csv}");

    let apt = emit(MILL, &params(FirmwareFlavor::Apt));
    assert_eq!(apt.iter().filter(|l| *l == "RAPID").count(), 2, "{apt:?}");
    assert!(apt.iter().any(|l| l.starts_with("FEDRAT / MMPM, 100")));
    assert!(apt.iter().any(|l| l.starts_with("FEDRAT / MMPM, 400")));

    let krl = emit(MILL, &params(FirmwareFlavor::RobotKrl));
    assert_eq!(
        krl.iter().filter(|l| l.starts_with("  PTP {")).count(),
        2,
        "{krl:?}"
    );
    assert_eq!(
        krl.iter().filter(|l| l.starts_with("  LIN {")).count(),
        2,
        "{krl:?}"
    );
}

#[test]
fn a_rewritten_cut_stays_a_cut_with_and_without_a_mill_flavor() {
    for flavor in [
        FirmwareFlavor::Marlin,
        FirmwareFlavor::Rs274,
        FirmwareFlavor::Haas,
    ] {
        let out = assert_same_motion(MILL, flavor);
        assert!(out.contains(&"G1 F100 Z-2".to_string()), "{out:?}");
        assert!(out.contains(&"G1 F400 X50".to_string()), "{out:?}");
    }
}

/// Slicers write their travels as `G1`. They keep every meaning `travel` has downstream, and are
/// written back as `G1`.
#[test]
fn a_printer_travel_written_as_g1_is_still_a_travel_and_still_g1() {
    let source = "M83\nG1 X0 Y0 Z0.2 F9000\nG1 X10 E1 F1200\nG1 X50 F9000\nG0 X60\n";
    let toolpath = import_gcode(source, &GcodeImportParams::default()).unwrap();
    let travel: Vec<bool> = toolpath.segments.iter().map(|s| s.travel).collect();
    assert_eq!(travel, [true, false, true, true]);
    let out = emit(source, &EmitParams::default());
    assert_eq!(
        out,
        [
            "G1 F9000 X0 Y0 Z0.2",
            "G1 F1200 X10 E1",
            "G1 F9000 X50",
            "G0 X60"
        ]
    );
    assert_same_motion(source, FirmwareFlavor::Marlin);
}

// ---------------------------------------------------------------------------------------------
// Defect 2: preserved lines that move the machine or its origin.
// ---------------------------------------------------------------------------------------------

#[test]
fn homing_forgets_every_axis() {
    let out = assert_same_motion(
        "G1 X5 Y5 Z10\nG28\nG1 Z10\nG1 X50 Y50\n",
        FirmwareFlavor::Marlin,
    );
    let home = out.iter().position(|l| l == "G28").unwrap();
    assert!(out[home..].iter().any(|l| l == "G1 Z10"), "{out:?}");
    // One axis named is not one axis moved: printers travel in XY to probe Z.
    for home in ["G28 X", "G28 X0", "G28 Z P0", "G28 X Y", "G91 G28 Z0\nG90"] {
        assert_same_motion(
            &format!("G1 X5 Y5 Z10 F600\n{home}\nG1 Z10\nG1 X5\nG1 X50 Y5\n"),
            FirmwareFlavor::Marlin,
        );
    }
}

#[test]
fn an_origin_reset_is_not_a_known_position() {
    let out = assert_same_motion("G1 X200\nG92 X0\nG1 X200\n", FirmwareFlavor::Marlin);
    let reset = out.iter().position(|l| l == "G92 X0").unwrap();
    assert!(out[reset..].contains(&"G1 X200".to_string()), "{out:?}");
    assert_same_motion(
        "G1 X200 Y10 F600\nG92 X0\nG1 Y20\nG1 X200\nG92\nG1 X200 Y20\n",
        FirmwareFlavor::Rs274,
    );
}

#[test]
fn preserved_lines_run_in_the_units_and_modes_they_were_written_in() {
    let out = assert_same_motion(
        "G20\nG90\nG1 X2 Y0 F10\nG92 X1\nG1 X2 F20\n",
        FirmwareFlavor::Rs274,
    );
    let reset = out.iter().position(|l| l == "G92 X1").unwrap();
    let units = out[..reset]
        .iter()
        .rev()
        .find(|l| *l == "G20" || *l == "G21")
        .unwrap();
    assert_eq!(units, "G20", "{out:?}");

    for source in [
        // relative distance, from a stated position and from an unstated one
        "G90\nG1 X10 Y10 Z1 F600\nG91\nG1 X5\nM106 S9\nG1 X5\nG28\nG1 Z5\nG90\nG1 X1 Y1 Z1\n",
        "G91\nG1 Z5 F300\nG90\nG28 X\nG1 X60 F1200\nG1 Y20\n",
        // absolute extrusion, with resets, a flow multiplier and a tool change
        "M82\nG92 E0\nG1 X10 E1 F600\nG92 E0\nG1 X20 E1\nG1 E0.5\nM104 S200\nG1 E1\nG1 X30 E2\n",
        "M82\nG92 E0\nM221 S90\nG1 X10 E1 F600\nM106 S1\nG1 X20 E2\nT1\nG1 X30 E3\nG92 E0\nG1 X9 E1\n",
        "G20\nG91\nM83\nG1 X1 E0.1 F10\nM204 S5\nG1 X1 E0.1\nM600\nG1 X1 E0.1\n",
        // feedrate stated on its own line, then left to the machine
        "G1 X1 Y1 F600\nF1200\nG1 X2\nM600\nG1 X3\nG1 X4 F50\n",
    ] {
        assert_same_motion(source, FirmwareFlavor::Marlin);
    }
}

#[test]
fn machine_frame_moves_offsets_and_tool_changes_are_not_guessed_at() {
    for source in [
        "G54\nG0 X1 Y1 Z5\nG53 G0 Z0\nG1 X1 F100\nG1 Z5\nG1 X9 Y9\n",
        "G0 X1 Y1 Z5\nG54\nG1 X1 Y2 F100\nG1 Z5\n",
        "G0 X1 Y1 Z5\nG54 G0 X1 Y2\nG1 X1 F100\nG1 Z5\n",
        "G0 X1 Y1 Z5\nT2 M6\nG1 X1 F100\nG1 Y1 Z5\n",
        "G0 X1 Y1 Z5\nT2\nG1 X1 F100\nG1 Y1 Z5\n",
        "G0 X1 Y1 Z5\nG43 H1\nG1 X1 F100\nG1 Y1 Z5\n",
    ] {
        assert_same_motion(source, FirmwareFlavor::Rs274);
    }
}

/// On RepRapFirmware a relative `E` leaves the coordinate, so after moves in `M83` a copied
/// absolute `E` counted from where the file was before them (F80).
#[test]
fn a_copied_absolute_e_finds_the_coordinate_of_the_source() {
    for copied in [
        "M106 S9",
        "M566 X60",
        "T0",
        "G10\nG1 X25 F6000\nG11",
        "G92 X20",
        "G92",
        "M400\nG1 X24\nM400",
        "M83\nM82",
        "G91\nG1 Z1\nG90\nM82",
    ] {
        let source = format!(
            "M82\nG1 X10 Y10 Z1 F600\nG1 X11 E1\nG1 X20 E9.87654\n{copied}\nG1 X30 E11 S1\nG1 X31 E12\n"
        );
        for mode in [
            OptimizeMode::Safe,
            OptimizeMode::Balanced,
            OptimizeMode::Max,
        ] {
            for relative_e in [true, false] {
                let params = EmitParams {
                    relative_e,
                    ..EmitParams::default()
                };
                let out = rewrite(&source, &params, mode).expect("rewrite");
                if let Err(difference) = same_print(&lines(&source), &out) {
                    panic!("{mode:?} relative_e={relative_e}: {difference}\n{source}\n{out:#?}");
                }
            }
        }
    }
}

/// The coordinate is stated only for a copied line that counts from it.
#[test]
fn the_coordinate_is_stated_only_where_a_copied_line_needs_it() {
    let states = |source: &str| {
        let out = rewrite_safe(source, &EmitParams::default()).expect("rewrite");
        out.iter().filter(|line| line.starts_with("G92")).count()
    };
    let print = "M82\nG1 X10 Y10 Z1 F600\nG1 X11 E1\nG1 X20 E2\n";
    assert_eq!(states(&format!("{print}G1 X30 E3 S1\n")), 1);
    assert_eq!(states(&format!("{print}M106 S9\nG1 X30 E3\n")), 0);
    assert_eq!(states(&format!("{print}G92 E0\nG1 X30 E3 S1\n")), 1);
    assert_eq!(states(&format!("{print}G1 X30 S1\n")), 0);
    // The source's own `G92 E0` ends what the span left behind, so nothing is missing after the tool change.
    let reset = format!("{print}G92 E0\nT0\nG1 X5 F6000\nG1 X30 E3 S1\n");
    assert_eq!(states(&reset), 1);
    assert_eq!(states(&print.replace("M82", "M83")), 0);
    // Klipper and Marlin do not run this `M83`, so there the last line counts from E2 at the full factor.
    let unclear = format!("M221 S90\n{print}G1 X24 M83\nG1 X30 E3 S1\n");
    assert_eq!(states(&unclear), 1);
}

/// Firmwares run one command of a line or all of them, so the `E` of a copied line may count as absolute on
/// one of them only. The coordinate is stated there too.
#[test]
fn a_copied_e_that_any_firmware_counts_as_absolute_finds_the_coordinate() {
    let states = |source: &str| {
        let out = rewrite_safe(source, &EmitParams::default()).expect("rewrite");
        out.iter().filter(|line| *line == "G92 E1000").count()
    };
    let print = "M82\nG1 X10 Y10 Z0.3 F1200\nG1 X20 E1000\n";
    for copied in [
        "G1 X33 E1001 M83",
        "G1 E1001 M83",
        "M106 S5 G1 X33 E1001",
        "M106 S5 G1 X33 E1001 M83",
        "M104 S200 G1 X33 E1001",
        "M107 G1 X33 E1001",
        "M204 S500 G1 X33 E1001",
        "M73 P5 G1 X33 E1001",
        "M221 S95 G1 X33 E1001",
        "M83 M82 G1 E1001",
        "G28 X G1 X33 E1001",
        "M106 S9\nM82 G1 E1001 M83",
        "M118 S\"hi; G1\" G1 X33 E1001",
        "G28 XG1 X33 E1001",
    ] {
        for end in ["", "G92 E0\n", "M6 T0\n"] {
            let source = format!("{print}{copied}\n{end}");
            assert_eq!(states(&source), 1, "{source}");
        }
    }
    // Behind such a text only some firmwares move, so the next move starts from an unknown `E` and is kept.
    for copied in ["M118 S\"hi\" G1 X33 E1001", "G28 XG1 X33 E1001"] {
        let source = format!("{print}{copied}\nG1 X40 E1002\n");
        let out = rewrite_safe(&source, &EmitParams::default()).expect("rewrite");
        assert!(out.contains(&"G1 X40 E1002".to_string()), "{out:#?}");
    }
    // Between two `M83` only the `M82` on the line itself makes the `E` absolute.
    let within = format!("{print}M83\nG1 X21 S1\nM82 G1 E1001 M83\n");
    assert_eq!(states(&within), 1);
    for other in [
        "M106 S5 G1 X33",
        "M83\nM106 S5 G1 X33 E1",
        "M117 G1 E5",
        "M204 S500 E5",
    ] {
        assert_eq!(states(&format!("{print}{other}\n")), 0, "{other}");
    }
}

/// Where a command is unknown a macro of that name may run, so `E` is stated anew before a move is rewritten.
#[test]
fn the_e_coordinate_is_unknown_after_a_command_that_some_firmware_does_not_have() {
    for command in [
        "G30",
        "G53 G1 X5",
        "G55",
        "G80",
        "G93\nG94",
        "G94",
        "G1 X5 H1",
    ] {
        let source = format!(
            "M82\nG1 X10 Y10 Z1 F600\nG1 X20 E2\n{command}\nG1 X30 Y10 Z1 F600\nG1 X40 E3\nG1 X50 E4\n"
        );
        let out = rewrite_safe(&source, &EmitParams::default()).expect("rewrite");
        assert!(
            out.contains(&"G1 X40 E3".to_string()),
            "{command}: {out:#?}"
        );
        assert!(
            !out.contains(&"G1 X50 E4".to_string()),
            "{command}: {out:#?}"
        );
    }
}

/// What every firmware has, and leaves `E` alone, keeps no move from being rewritten.
#[test]
fn the_e_coordinate_is_known_after_a_command_that_leaves_it_alone_everywhere() {
    for command in [
        "G21",
        "G90\nM82",
        "G91\nG90\nM82",
        "G17",
        "G4 P5",
        "G28 X",
        "M106 S9",
        "M107",
        "M104 S200",
        "M204 S500",
        "M73 P5",
        "M400",
        "M117 hi",
        "G1 X5 Q1",
    ] {
        let source = format!(
            "M82\nG1 X10 Y10 Z1 F600\nG1 X20 E2\n{command}\nG1 X30 Y10 Z1 F600\nG1 X40 E3\nG1 X50 E4\n"
        );
        let out = rewrite_safe(&source, &EmitParams::default()).expect("rewrite");
        assert!(
            !out.contains(&"G1 X40 E3".to_string()),
            "{command}: {out:#?}"
        );
    }
}

/// In a program without `E` a mode that some printer does not know changes neither the feedrate of its line nor
/// how the spans are written.
#[test]
fn a_mode_unknown_to_some_printer_changes_nothing_without_extrusion() {
    let source = "G21\nG94 F300\nG1 X10 Y10 Z0\nG54\nG1 X20 Y10 Z0\nG1 X30\n";
    let imported = import_gcode_with_map(source, &GcodeImportParams::default()).unwrap();
    assert!(imported
        .toolpath
        .segments
        .iter()
        .all(|move_| move_.speed.0 == 300.0));
    let absolute = EmitParams {
        relative_e: false,
        ..EmitParams::default()
    };
    let out = rewrite_safe(source, &absolute).expect("rewrite");
    assert!(!out.contains(&"M83".to_string()), "{out:#?}");
}

/// A file that mixes the modes itself has two amounts for the first absolute `E`, and keeps both.
#[test]
fn a_file_that_mixes_the_modes_of_e_keeps_both_amounts() {
    for source in [
        "M83\nG1 X5 Y5 Z1 F600\nG1 X10 E5\nM82\nG1 X20 E6\nG1 X30 E7\n",
        "M83\nG1 X5 Y5 Z1 F600\nG1 X10 E5\nG1 X15 E5\nM106 S9\nM82\nG1 X20 E6\nG1 X30 E7\nG1 X40 E8 S1\n",
        "M82\nG1 X5 Y5 Z1 F600\nG1 X10 E5\nM83\nG1 E-0.8\nG1 X15\nM82\nG1 X20 E6\nG1 X30 E7\nG1 X40 E8 S1\n",
        "M221 S90\nM83\nG1 X5 Y5 Z1 F600\nG1 X10 E5\nM82\nG1 X20 E6\nG1 X30 E7\n",
    ] {
        assert_survives(source);
        assert_same_print(source);
    }
    // Nothing reads the coordinate before the file states it, so nothing has to stay.
    let source = "M83\nG1 X5 Y5 Z1 F600\nG1 X10 E5\nG92 E0\nM82\nG1 X20 E6\n";
    assert_survives(source);
    let kept = import_gcode_with_map(source, &GcodeImportParams::default()).expect("import");
    let rewritten: usize = kept
        .rewrite_spans()
        .iter()
        .map(|s| s.span.segment_count)
        .sum();
    assert_eq!(rewritten, 3);
}

/// A named macro has no `LETTER value` form and the importer refuses the file, which is the safe
/// answer: nothing says where such a macro leaves the machine.
#[test]
fn a_named_macro_is_refused_rather_than_rewritten_around() {
    let error = rewrite_safe(
        "G1 X5 Y5 Z10\nPRINT_START BED=60\nG1 Z10\n",
        &EmitParams::default(),
    )
    .unwrap_err();
    assert!(error.contains("line 2"), "{error}");
}

fn conformance(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance")
        .join(path)
}

#[test]
fn the_slicer_corpus_survives_a_safe_rewrite() {
    let mut files = 0;
    for entry in std::fs::read_dir(conformance("slicer-corpus")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "gcode") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        let rewritten = rewrite_safe(&source, &EmitParams::default()).expect("rewrite");
        match same_motion(&lines(&source), &rewritten) {
            Ok(moves) => assert!(moves > 5_000, "{}: only {moves} moves", path.display()),
            Err(difference) => panic!("{}: {difference}", path.display()),
        }
        // Copying everything would pass the comparison too.
        let imported = import_gcode_with_map(&source, &GcodeImportParams::default()).unwrap();
        assert_eq!(imported.unstated_e_mode(), None, "{}", path.display());
        let spans = imported.rewrite_spans();
        let rewritten: usize = spans.iter().map(|s| s.span.segment_count).sum();
        // Bambu primes before it states the mode of `E`, and those moves are kept too.
        let stated = source.lines().position(|l| l.starts_with("M83")).unwrap();
        let primes = |l: &&str| l.starts_with(['G']) && l.contains(" E") && !l.starts_with("G92");
        let primes = source.lines().take(stated).filter(primes).count();
        assert!(primes <= 8, "{}: {primes} primes", path.display());
        let kept = imported.toolpath.segments.len() - rewritten - primes;
        assert!(kept <= 25, "{}: {kept} moves kept", path.display());
        files += 1;
    }
    assert_eq!(files, 7);
}

#[test]
fn the_cnc_golden_survives_a_safe_rewrite() {
    let source = std::fs::read_to_string(conformance("reports/cnc/pocket-rect-rs274.ngc")).unwrap();
    for flavor in [
        FirmwareFlavor::Rs274,
        FirmwareFlavor::Haas,
        FirmwareFlavor::Marlin,
    ] {
        assert_same_motion(&source, flavor);
    }
}

// ---------------------------------------------------------------------------------------------
// Review findings: constructs outside plain motion lines.
// ---------------------------------------------------------------------------------------------

fn assert_survives(source: &str) {
    for flavor in [FirmwareFlavor::Marlin, FirmwareFlavor::Rs274] {
        if flavor == FirmwareFlavor::Rs274 && source.contains('E') {
            continue;
        }
        for relative_e in [true, false] {
            let params = EmitParams {
                relative_e,
                ..params(flavor)
            };
            let rewritten = rewrite_safe(source, &params).expect("rewrite");
            if let Err(difference) = same_motion(&lines(source), &rewritten) {
                panic!(
                    "{flavor:?} relative_e={relative_e}: {difference}\n--- source\n{source}\n\
                     --- rewritten\n{}",
                    rewritten.join("\n")
                );
            }
        }
    }
}

#[test]
fn axis_words_beside_another_command_are_seen() {
    for source in [
        "G0 X0 Y0 Z5\nG1 X1 F100\nZ-1 M8\nG0 Z5\nG0 X50\n",
        "G1 X0 Y0 Z-1 F100\nZ5 M9\nG0 X50\nG1 Z-1\n",
        "G0 X0 Y0 Z5\nG90 X10\nG1 X0 F100\n",
        "G0 X0 Y0 Z5\nG17 X10\nG1 X0 F100\n",
        "G0 X0 Y0 Z5\nG94 X50\nG1 X0 F100\n",
        "G0 X0 Y0 Z5\nG20 X2\nX3\nG21\nG1 X0 F100\n",
        "G0 X0 Y0 Z5\nG91 X50\nX5\nG90\nX5\n",
        "G0 X0 Y0 Z5\nG43 H1 Z15\nG0 Z5\n",
        "G1 X0 Y0 Z5 F100\nM8 X9\nG1 X0\nT1 M6 X9\nG1 X0\n",
        "M82\nG1 X0 Y0 Z1 E1 F600\nG90 E5\nG1 X9 E6\n",
    ] {
        assert_survives(source);
    }
}

#[test]
fn an_unknown_extruder_coordinate_is_not_restated() {
    for source in [
        "M82\nG1 X0 Y0 Z1 E10 F600\nT1\nG1 X10 E20\nG1 X20 E30\nT0\nG1 X0\nM106 S1\nG1 X10 E31\n",
        "M82\nG91\nG1 X1 E30 F600\nG90\nG1 X0 Y0 Z1\nM106 S9\nG1 X10 E31\n",
        "M82\nG1 X0 Y0 Z1 E10 F600\nT1\nM83\nG1 X5 E1\nM82\nG1 X9 E12\n",
        "M221 S90\nM83\nG1 X0 Y0 Z1 E1 F600\nT1\nG1 X5 E1\nM82\nG1 X9 E3\n",
        "M221 S90\nM82\nG1 X0 Y0 Z1 E10 F600\nT1\nG1 X9 E12\nG92 E0\nM221 S80\nG1 X1 E1\n",
        // a `G92` without words may zero the extruder
        "M82\nG1 X0 Y0 Z1 E5 F600\nG92\nG1 X10 Y0 Z1 E1\n",
    ] {
        assert_survives(source);
    }
}

#[test]
fn cycles_planes_and_feed_modes_are_left_alone() {
    for source in [
        "G0 X0 Y0 Z5\nG81 X10 Y10 Z-5 R2 F100\nX20\nX30\nG80\nG0 Z5\nG0 X0\n",
        "G0 X0 Y0 Z5\nG73 X10 Y10 Z-5 R2 F100\nY20\nG0 Z5\nX5\n",
        "G90\nG18\nG0 X0 Y0 Z0\nG2 X10 Z0 I5 K1 F100\nG1 X0\nG17\nG2 X10 Y0 I5 J0\n",
        "G19\nG0 X0 Y0 Z0\nG3 Y10 Z0 I0 J5 K0 F100\nG17\nG1 X5\n",
        "G93\nG1 X0 Y0 Z1 F5\nG1 X1 F5\nG1 X2 F5\nG94\nG1 X3 F100\nG1 X4\n",
        "G0 X0 Y0 Z0\nG90.1\nG2 X10 Y0 I5 J0 F100\nG91.1\nG2 X20 Y0 I5 J0\n",
        "G70\nG0 X1 Y1 Z1\nG1 X2 F10\nG21\nG1 X2 F10\n",
    ] {
        assert_survives(source);
    }
}

#[test]
fn spindle_and_coolant_words_on_a_move_survive() {
    let source = "G0 X0 Y0 Z5 M3 S1000\nG1 Z-1 F100 M8\nG1 X50\nG0 Z5 M9\nM5\nG0 X0\n";
    assert_survives(source);
    let out = rewrite_safe(source, &params(FirmwareFlavor::Rs274)).unwrap();
    assert!(out.contains(&"G0 X0 Y0 Z5 M3 S1000".to_string()), "{out:?}");
}

/// Deterministic programs mixing plain motion with everything the rewriter has to stay out of.
#[test]
fn generated_programs_survive_a_safe_rewrite() {
    struct Random(u64);
    impl Random {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) % n
        }
        fn axes(&mut self) -> String {
            let mut out = String::new();
            let mask = 1 + self.below(7);
            for (bit, letter) in ["X", "Y", "Z"].iter().enumerate() {
                if mask & (1 << bit) != 0 {
                    out += &format!(" {letter}{}", self.below(12) as i64 - 3);
                }
            }
            out
        }
    }
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut compared, mut refused, mut plain) = (0, 0, 0);
    for case in 0..3200 {
        let extruding = case % 2 == 0;
        let mut program = vec![
            ["G21 G90", "G20", "G91", "G21"][random.below(4) as usize].to_string(),
            if extruding && random.below(2) == 0 {
                "M83"
            } else {
                "M82"
            }
            .to_string(),
        ];
        if !extruding {
            program.pop();
        }
        for _ in 0..4 + random.below(14) {
            let axes = random.axes();
            let feed = if random.below(3) == 0 {
                format!(" F{}", 100 * (1 + random.below(9)))
            } else {
                String::new()
            };
            let e = if extruding && random.below(2) == 0 {
                format!(" E{}", random.below(6))
            } else {
                String::new()
            };
            program.push(match random.below(37) {
                // straight on, with the filament per millimetre of the move before or another one
                35..=36 if extruding => {
                    let mut run = "G90\nM83\nG1 X20 Y0 Z1".to_string();
                    for x in 0..2 + random.below(3) {
                        let e = ["0.2", "0.2", "0.05", "0", "-0.2"][random.below(5) as usize];
                        run += &format!("\nG1 X{} E{e}", 22 + 2 * x);
                    }
                    run
                }
                0..=8 => format!("G1{axes}{e}{feed}"),
                9..=11 => format!("G0{axes}{feed}"),
                12..=14 => format!("{}{e}{feed}", axes.trim()),
                // from a stated start, because import refuses an arc whose radii disagree
                15 => {
                    let x = 2 + 2 * random.below(3);
                    let code = 2 + random.below(2);
                    format!("G90\nG0 X0 Y0\nG{code} X{x} Y0 I{} J0{e}", x / 2)
                }
                16 => format!("G18\nG2 X{} Z1 I2 J0 K1", random.below(9)),
                17 => format!("G{}", 17 + random.below(3)),
                18 => format!("G{}", 90 + random.below(2)),
                19 => format!("G{}", 20 + random.below(2)),
                20 => format!(
                    "G{}{axes}",
                    [17, 20, 21, 40, 54, 90, 91, 94][random.below(8) as usize]
                ),
                21 => format!("{} M{}", axes.trim(), 7 + random.below(3)),
                22 => format!("G1{axes}{feed} M3 S{}", 100 * random.below(5)),
                23 => format!("G81{axes} R2{feed}"),
                24 => "G80".to_string(),
                25 => format!("G{}", [93, 94, 94, 70][random.below(4) as usize]),
                26 => ["G28", "G28 X", "G92", "G53 G0 Z0"][random.below(4) as usize].to_string(),
                27 => format!("G92{axes}"),
                28 if extruding => format!("G92 E{}", random.below(5)),
                29 if extruding => format!("M{}", 82 + random.below(2)),
                30 if extruding => format!("M221 S{}", 80 + 10 * random.below(3)),
                31 => [
                    "T1",
                    "M600",
                    "M6 T2",
                    "G150.1",
                    "G68 R5",
                    "M221 X0 Y0 Z0",
                    "G41 D1 X5",
                    "G42 D1",
                    "M38 G91",
                    "M38 G20",
                    "M36 G93",
                    "M38 G41 D1",
                    "M23 G18",
                    "G28 X G91",
                    "M38 (LOW GEAR)",
                    "M38 (LOW GEAR) G91",
                    "M8 (USE G91)",
                    "M8 (USE G91) G20",
                    "M8 (A;B) G91",
                    "M8 (OPEN G91",
                    "G54 (SEE G55 X5)",
                    "G80 (CANCEL G81)",
                ][random.below(22) as usize]
                    .to_string(),
                32 => [
                    "M106 S9",
                    "M106 P0 S1 X0.8",
                    "M107 X1",
                    "M109 S200 B230",
                    "M117 G91",
                    "M118 G20 X5",
                ][random.below(6) as usize]
                    .to_string(),
                33 if !extruding => {
                    ["M98 P7", "M97 P8", "M98 P9"][random.below(3) as usize].to_string()
                }
                _ => [
                    "G4 P100",
                    "F300",
                    "M205 X8 Y8",
                    "M900 K1",
                    "G0 X1 G1 Y2",
                    "N5 G1 X3",
                ][random.below(6) as usize]
                    .to_string(),
            });
        }
        if !extruding && random.below(2) == 0 {
            let body =
                |random: &mut Random| format!("G1{} F100\nG0{}", random.axes(), random.axes());
            program.push(format!("M30\nO7\n{}\nM99", body(&mut random)));
            program.push(format!("N8 {}\nG91\nM99", body(&mut random)));
        }
        let source = program.join("\n");
        let flavor = if extruding {
            FirmwareFlavor::Marlin
        } else {
            FirmwareFlavor::Rs274
        };
        for relative_e in [true, false] {
            let params = EmitParams {
                relative_e,
                ..params(flavor)
            };
            let Ok(rewritten) = rewrite_safe(&source, &params) else {
                refused += 1;
                continue;
            };
            if let Err(difference) = same_motion(&lines(&source), &rewritten) {
                panic!(
                    "program {case} relative_e={relative_e}: {difference}\n--- source\n{source}\n\
                     --- rewritten\n{}",
                    rewritten.join("\n")
                );
            }
            compared += 1;
            plain += usize::from(rewritten != lines(&source));
        }
    }
    // The comparison means nothing if everything is refused, or copied unchanged.
    assert!(
        compared > 4500 && plain > 3500,
        "{compared} compared, {refused} refused, {plain} rewritten"
    );
}

// ---------------------------------------------------------------------------------------------
// Second review: reordering, control flow, and words that belong to a printer command.
// ---------------------------------------------------------------------------------------------

/// Everything `max` may not change about a printer program. Copied lines carry a comment and are the
/// checkpoints; between two of them the runs may be reordered, coasted and hopped over.
fn same_print(source: &[String], rewritten: &[String]) -> Result<usize, String> {
    let mut deposits = 0;
    for controller in CONTROLLERS.into_iter().filter(|c| !c.cnc) {
        deposits = same_print_on(controller, source, rewritten)
            .map_err(|difference| format!("{controller:?}: {difference}"))?;
    }
    Ok(deposits)
}

fn same_print_on(
    controller: Controller,
    source: &[String],
    rewritten: &[String],
) -> Result<usize, String> {
    let (before, want) = Machine::new(controller).trace(source);
    let (after, got) = Machine::new(controller).trace(rewritten);
    if want.len() != got.len() {
        return Err(format!("{} copied lines became {}", want.len(), got.len()));
    }
    let (mut from, mut from_got, mut deposits) = (0, 0, 0);
    for (want, got) in want.iter().zip(&got) {
        let feeds = match (want.feed, got.feed) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-3,
            (a, b) => a == b,
        };
        if want.line != got.line
            || !close(want.at, got.at)
            || !feeds
            || (want.flow, want.modes) != (got.flow, got.modes)
        {
            return Err(format!(
                "a copied line finds another machine\n{want:?}\n{got:?}"
            ));
        }
        let source = &before[from..want.events];
        let written = &after[from_got..got.events];
        (from, from_got) = (want.events, got.events);

        // Coasting stops the flow over the last 0.3 mm of a run, or half of a shorter one. Any move may
        // be the last of its run.
        let (mut total, mut coasted) = (0.0, 0.0);
        for event in source {
            let length = distance(event.from, event.to);
            total += event.extruded;
            if length > 0.0 && event.extruded > 0.0 {
                coasted += event.extruded * (0.3 / length).min(0.5);
            }
        }
        // Every retraction is still there, and still followed by its own prime.
        let (pulled, starved, primed) = filament_state(source);
        let (pulled_now, starved_now, primed_now) = filament_state(written);
        if (pulled - pulled_now).abs() > 1e-5 * (1 + written.len()) as f64
            || starved_now > starved + 1e-5
            || primed_now > primed + 1e-5
        {
            return Err(format!(
                "retracts {pulled_now} instead of {pulled}, prints with {starved_now} mm missing \
                 (source {starved}) and primes {primed_now} mm too much (source {primed}) before {want:?}"
            ));
        }
        let extruded: f64 = written.iter().map(|event| event.extruded).sum();
        let slack = 1e-5 * (1 + written.len()) as f64;
        if extruded > total + slack || extruded < total - coasted - slack {
            return Err(format!(
                "extrudes {extruded} instead of {total} (coasting may take {coasted}) before {want:?}"
            ));
        }

        let highest = source
            .iter()
            .map(|e| e.from[2].max(e.to[2]))
            .fold(f64::MIN, f64::max);
        let printed = |e: &&Event| e.extruded != 0.0;
        let heights: Vec<f64> = source.iter().filter(printed).map(|e| e.to[2]).collect();
        let rises = heights.windows(2).all(|pair| pair[0] <= pair[1]);
        let mut height = f64::MIN;
        for event in written {
            if event.rapid && !source.iter().any(|e| e.rapid) {
                return Err(format!("a rapid the source does not have: {event:?}"));
            }
            if event.from[2].max(event.to[2]) > highest + 0.4 + POSITION_TOLERANCE_MM {
                return Err(format!("moves higher than a hop: {event:?}"));
            }
            if event.extruded == 0.0 {
                continue;
            }
            deposits += 1;
            let middle = std::array::from_fn(|k| (event.from[k] + event.to[k]) / 2.0);
            for point in [event.from, middle, event.to] {
                if !source.iter().any(|e| {
                    e.extruded != 0.0
                        && distance_to_chord(point, e.from, e.to) < POSITION_TOLERANCE_MM
                }) {
                    return Err(format!("deposits where the source does not: {event:?}"));
                }
            }
            // As thick as some bead of the source at that place. A mix of two beads is neither.
            let length = distance(event.from, event.to);
            if length > 0.0
                && !source.iter().any(|e| {
                    let of_source = distance(e.from, e.to);
                    of_source > 0.0
                        && distance_to_chord(middle, e.from, e.to) < POSITION_TOLERANCE_MM
                        && same_bead(event.extruded, length, e.extruded / of_source)
                })
            {
                return Err(format!("another filament per millimetre: {event:?}"));
            }
            if rises && event.to[2] < height - POSITION_TOLERANCE_MM {
                return Err(format!("prints below a layer already printed: {event:?}"));
            }
            height = height.max(event.to[2]);
        }
    }
    Ok(deposits)
}

/// Filament retracted in total, the most retracted since the last bead when the next one began, and the most that
/// was pushed out in place beyond what had been retracted.
fn filament_state(events: &[Event]) -> (f64, f64, f64) {
    let (mut pulled, mut starved, mut primed) = (0.0, 0.0_f64, 0.0_f64);
    let mut missing = 0.0_f64;
    for event in events {
        if event.extruded < 0.0 {
            pulled -= event.extruded;
        } else if event.extruded > 0.0 && distance(event.from, event.to) > 0.0 {
            starved = starved.max(missing);
            // How much of it the bead makes up for depends on where the bead was coasted.
            missing = 0.0;
            continue;
        } else {
            primed = primed.max(event.extruded - missing);
        }
        missing = (missing - event.extruded).max(0.0);
    }
    (pulled, starved, primed)
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

fn assert_same_print(source: &str) -> (usize, bool) {
    let mut result = (0, false);
    for mode in [
        OptimizeMode::Safe,
        OptimizeMode::Balanced,
        OptimizeMode::Max,
    ] {
        for relative_e in [true, false] {
            let params = EmitParams {
                relative_e,
                ..EmitParams::default()
            };
            let rewritten = rewrite(source, &params, mode).expect("rewrite");
            match same_print(&lines(source), &rewritten) {
                Ok(deposits) => result = (deposits, reorders(source, &rewritten)),
                Err(difference) => panic!(
                    "{mode:?} relative_e={relative_e}: {difference}\n--- source\n{source}\n\
                     --- rewritten\n{}",
                    rewritten.join("\n")
                ),
            }
        }
    }
    result
}

/// A source that does not state the mode of `E` in time is rewritten so that it is right in `M82` and `M83`.
fn assert_same_in_both_modes_of_e(source: &str) {
    for mode in [
        OptimizeMode::Safe,
        OptimizeMode::Balanced,
        OptimizeMode::Max,
    ] {
        for relative_e in [true, false] {
            let params = EmitParams {
                relative_e,
                ..EmitParams::default()
            };
            let rewritten = rewrite(source, &params, mode).expect("rewrite");
            for in_force in ["M82", "M83"] {
                let after = |program: &[String]| [&[in_force.to_string()], program].concat();
                if let Err(difference) = same_print(&after(&lines(source)), &after(&rewritten)) {
                    panic!(
                        "{in_force}, {mode:?} relative_e={relative_e}: {difference}\n--- source\n\
                         {source}\n--- rewritten\n{}",
                        rewritten.join("\n")
                    );
                }
            }
        }
    }
}

/// `X1 E1` to `X5 E1` is 5 mm in `M83`; as one absolute move it was 1 mm.
#[test]
fn moves_with_e_are_copied_until_the_file_states_its_mode() {
    let safe = |source: &str| {
        let rewritten = rewrite_safe(source, &EmitParams::default()).unwrap();
        rewritten.join("\n")
    };
    let beads = "G1 X1 E1\nG1 X2 E1\nG1 X3 E1\nG1 X4 E1\nG1 X5 E1";
    let source = format!("G90\nG1 X0 Y0 Z1 F600\n{beads}\nG0 X9\nM83\nG1 X10 E1\nG1 X11 E1\n");
    assert_same_in_both_modes_of_e(&source);
    // No second `G90` before the `M83`: on Marlin it would end an `M83` that is in force.
    let expected = format!(
        "G90\nG21\nG1 F600 X0 Y0 Z1\n{beads}\nG21\nG0 X9\nM83\nG21\nG90\nM83\nG1 X10 E1\nG1 X11 E1"
    );
    assert_eq!(safe(&source), expected);
    // F79: the same after a line that some firmware reads otherwise.
    let rewritten = safe("G90\nM83\nM104 S200 M82\nG0 X23 Y50 F600\nG1 X30 E1\nG1 X40 E1\n");
    assert!(rewritten.ends_with("M82\nG21\nG0 F600 X23 Y50\nG1 X30 E1\nG1 X40 E1"));
    // `G91` sets it there too, and without a `G90` the machine may still be in `G91`: all is copied.
    for modes in [
        "M105",
        "M104 S200 G90",
        "G90\nG91",
        "M82\nG91\nM82\nM104 S200 M83",
    ] {
        let source = format!("{modes}\nG0 X1 Y0 Z1 F600\nG0 X2\nG0 X4\nG1 X5 E1");
        assert_eq!(safe(&source), source);
    }
    // Nor does such a move say where the machine is after a `G90`.
    let rewritten = safe("G1 X1 Y1 Z1 F600\nG1 X5 E1\nG0 Y4\nG90\nG0 X9\n");
    assert!(rewritten.ends_with("G90\nG21\nG0 F600 X9"), "{rewritten}");
}

/// F95: Klipper does not know a feedrate without a command, whatever else the file has.
#[test]
fn a_feedrate_is_put_back_with_a_command_on_a_printer() {
    for more in ["G28 X", "M104 S200", "G1 X3 E1", "M117 M83\nG1 X3 Y3 Z3"] {
        for modes in ["G20", "G20\nG90", "G20\nG90\nM117 M83"] {
            let source = format!("{modes}\nG1 X1 Y1 Z1 F50\n{more}\nG0 X4\n{more}\n");
            for line in rewrite_safe(&source, &EmitParams::default()).unwrap() {
                assert!(!line.starts_with('F'), "{line}\n{source}");
            }
        }
    }
}

/// The mode of `E` means nothing to a program that moves none, so nothing about it is unknown.
#[test]
fn a_program_without_e_is_rewritten_as_with_a_stated_mode() {
    let rewritten = rewrite_safe(MILL, &EmitParams::default()).unwrap();
    let stated = rewrite_safe(&format!("M82\n{MILL}"), &EmitParams::default()).unwrap();
    assert_eq!(rewritten, stated[1..]);
    assert!(rewritten[1..].contains(&"G90".to_string()));
}

/// Whether the deposits come in another order than in the source.
fn reorders(source: &str, rewritten: &[String]) -> bool {
    let controller = CONTROLLERS[4];
    let source: Vec<Event> = Machine::new(controller).run(&lines(source));
    let mut last = 0;
    Machine::new(controller)
        .run(rewritten)
        .iter()
        .filter(|event| event.extruded != 0.0)
        .filter_map(|event| {
            source.iter().position(|e| {
                e.extruded != 0.0
                    && [event.from, event.to]
                        .iter()
                        .all(|p| distance_to_chord(*p, e.from, e.to) < POSITION_TOLERANCE_MM)
            })
        })
        .any(|index| {
            let earlier = index < last;
            last = index;
            earlier
        })
}

#[test]
fn a_reordered_span_ends_where_the_source_does() {
    let islands = "M83\nG1 X0 Y0 Z1 F6000\nG1 X10 E1\nG0 X50\nG1 X60 E1\nG0 X12\nG1 X20 E1\n\
                   M106 S50 ; copied\nG1 Y10 E1\n";
    assert_same_print(islands);
    // With a fourth island there is something left to reorder.
    let (_, reordered) = assert_same_print(
        "M83\nG1 X0 Y0 Z1 F6000\nG1 X10 E1\nG0 X50\nG1 X60 E1\nG0 X12\nG1 X20 E1\nG0 X70\n\
         G1 X80 E1\nM106 S50 ; copied\nG1 Y10 E1\n",
    );
    assert!(reordered);
}

#[test]
fn a_retraction_before_a_travel_survives_coasting_and_reordering() {
    let source = "M83\nG1 X0 Y0 Z1 F6000\nG1 X10 E1\nG1 E-0.8\nG0 X50\nG1 E0.8\nG1 X60 E1\n";
    assert_same_print(source);
    let out = rewrite(source, &EmitParams::default(), OptimizeMode::Max).unwrap();
    for line in ["G1 X9.7 E0.97", "G1 X10 E0", "G1 E-0.8", "G1 E0.8"] {
        assert!(out.iter().any(|written| written == line), "{line}: {out:?}");
    }
    // Only some of these travels are retracted, so the islands cannot trade places freely.
    assert_same_print(
        "M83\nG1 X0 Y0 Z1 F6000\nG1 X10 E1\nG1 E-0.8\nG0 X50\nG1 E0.8\nG1 X60 E1\nG0 X12\nG1 X20 E1\n\
         G1 E-0.8\nG0 X70\nG1 E0.8\nG1 X80 E1\n",
    );
    // Retracted between all of them, they can.
    let (_, reordered) = assert_same_print(
        "M83\nG1 X0 Y0 Z1 F6000\nG1 X10 E1\nG1 E-0.8\nG0 X50\nG1 E0.8\nG1 X60 E1\nG1 E-0.8\nG0 X12\n\
         G1 E0.8\nG1 X20 E1\nG1 E-0.8\nG0 X70\nG1 E0.8\nG1 X80 E1\n",
    );
    assert!(reordered);
}

#[test]
fn a_bead_is_not_mixed_with_the_wipe_or_the_thinner_bead_after_it() {
    let wipe =
        "M83\nG1 X0 Y0 Z1 F600\nG1 X10 E1\nG1 X12 E-0.4\nG1 E-0.4\nG0 X50\nG1 E0.8\nG1 X60 E1\n";
    let thinner = "M83\nG1 X0 Y0 Z0.2 F1800\nG1 X10 E1\nG1 X20 E0.2\nG1 X20 Y10 E1\n";
    let dry = "M83\nG1 X0 Y0 Z1 F600\nG1 X10 E1\nG1 X12 E0\nG1 X14 E0.2\nG1 X16 E-0.4\nG1 X18 E0\n";
    for (source, kept) in [
        (wipe, &["G1 X12 E-0.4", "G1 E-0.4", "G1 E0.8"][..]),
        (thinner, &["G1 X20 E0.2"]),
        (
            dry,
            &["G1 X12 E0", "G1 X14 E0.2", "G1 X16 E-0.4", "G1 X18 E0"],
        ),
    ] {
        assert_survives(source);
        assert_same_print(source);
        for mode in [OptimizeMode::Safe, OptimizeMode::Balanced] {
            let out = rewrite(source, &EmitParams::default(), mode).unwrap();
            for line in ["G1 X10 E1"].iter().chain(kept) {
                assert!(
                    out.iter().any(|l| l.ends_with(&line[3..])),
                    "{mode:?} {line}: {out:?}"
                );
            }
        }
    }
}

#[test]
fn a_higher_layer_is_not_printed_before_a_lower_one() {
    assert_same_print(
        "M83\nG1 X0 Y0 Z1 F6000\nG1 X10 E1\nG0 X50 Z1\nG1 X60 E1\nG0 X12 Z1.2\nG1 X20 E1\n\
         G0 X70 Z1.2\nG1 X80 E1\n",
    );
}

/// The point 0.3 mm before the end of a bead is not known when its start is not.
#[test]
fn a_bead_from_a_partly_unknown_start_is_not_split() {
    for origin in ["G28 ; home", "G28 ; home\nG92 X5 ; origin"] {
        assert_same_print(&format!(
            "M83\nG1 X10 Y10 Z1 F6000\n{origin}\nG1 X54 Y45 E1\nG0 X12 Y38\nG1 X42 Y9 E1\n"
        ));
    }
}

#[test]
fn a_replacement_that_ends_elsewhere_is_refused() {
    let source = "M83\nG1 X0 Y0 Z1 F600\nG1 X10 E1\nM106 S9\nG1 Y10 E1\n";
    let imported = import_gcode_with_map(source, &GcodeImportParams::default()).unwrap();
    let whole: Vec<Toolpath> = imported
        .rewrite_spans()
        .into_iter()
        .map(|s| s.toolpath)
        .collect();
    let refuses = |change: &dyn Fn(&mut Toolpath)| {
        let mut spans = whole.clone();
        change(&mut spans[0]);
        let error = imported
            .emit_source_preserving_spans(&spans, &EmitParams::default())
            .unwrap_err();
        assert!(error.to_string().contains("ends"), "{error}");
    };
    refuses(&|span| span.segments[1].end[0] = Some(dry_core::Length::mm(9.0)));
    refuses(&|span| span.segments[1].end[2] = None);
    refuses(&|span| span.segments.truncate(1));
}

/// Printer programs through `max`: islands on several layers, some of them behind a retraction, with
/// copied lines in between.
#[test]
fn generated_prints_survive_every_mode() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut below = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) % n
    };
    let mut x = 0;
    // Never the point the machine is at.
    let mut point = |below: &mut dyn FnMut(u64) -> u64| {
        x = (x + 1 + below(58)) % 60;
        format!("X{x} Y{}", below(60))
    };
    let (mut deposits, mut reordered) = (0, 0);
    for case in 0..1000 {
        let absolute = case % 2 == 0;
        // Retract before no travel, before every one, or before some.
        let habit = below(3);
        let mut e = 0.0;
        let mut z = 1;
        let mut program = vec![if absolute { "M82" } else { "M83" }.to_string()];
        if below(4) > 0 {
            program.push(format!("G1 {} Z1 F6000", point(&mut below)));
        }
        for number in 0..6 + below(20) {
            let feed = ["", " F1200", " F6000"][below(3) as usize];
            match below(14) {
                // A bead that goes on straight as the same bead, a thinner one or a dry move, and then
                // perhaps a wipe, which is primed again before anything else is printed.
                12..=13 => {
                    let start = point(&mut below);
                    let mut at = 60;
                    program.push(format!("G1 {start}{feed}\nG1 X{at}"));
                    let beads = 1 + below(3);
                    let wipes = below(3);
                    let mut wiped = 0.0;
                    for number in 0..beads + wipes {
                        let length = 1 + below(4);
                        at += length;
                        let rate = if number < beads {
                            [0.1, 0.1, 0.02, 0.0][below(4) as usize]
                        } else {
                            [-0.1, -0.05][below(2) as usize]
                        };
                        let filament = rate * length as f64;
                        if filament < 0.0 {
                            wiped -= filament;
                        }
                        e = if absolute { e } else { 0.0 } + filament;
                        program.push(format!("G1 X{at} E{e:.5}"));
                    }
                    if wipes > 0 {
                        e = if absolute { e } else { 0.0 } + wiped;
                        program.push(format!("G0 {}\nG1 E{e:.5}", point(&mut below)));
                    }
                }
                0..=2 => {
                    for _ in 0..1 + below(3) {
                        e = if absolute { e } else { 0.0 } + (1 + below(3)) as f64;
                        program.push(format!("G1 {} E{e}{feed}", point(&mut below)));
                    }
                }
                3..=8 => {
                    let command = ["G0", "G1"][below(2) as usize];
                    let retracts = habit == 1 || (habit == 2 && below(2) == 0);
                    if retracts {
                        e = if absolute { e } else { 0.0 } - 0.8;
                        program.push(format!("G1 E{e:.4}"));
                    }
                    let rise = if below(6) == 0 {
                        z += 1;
                        format!(" Z{z}")
                    } else {
                        String::new()
                    };
                    program.push(format!("{command} {}{rise}{feed}", point(&mut below)));
                    if retracts {
                        e = if absolute { e } else { 0.0 } + 0.8;
                        program.push(format!("G1 E{e:.4}"));
                    }
                    e = if absolute { e } else { 0.0 } + 1.0;
                    program.push(format!("G1 {} E{e}", point(&mut below)));
                }
                9 => program.push(format!("M106 S{} ; {number}", below(255))),
                10 if absolute => {
                    e = 0.0;
                    program.push(format!("G92 E0 ; {number}"));
                }
                10 => program.push(format!("M221 S{} ; {number}", 80 + 10 * below(3))),
                _ => program.push(
                    [
                        "G28 ; home",
                        "G92 X5 ; origin",
                        "G91 ; mode\nG1 X3 F900\nG90 ; mode",
                    ][below(3) as usize]
                        .to_string(),
                ),
            }
        }
        // The same without a mode: right on a machine that is still in either.
        if case % 5 < 2 {
            assert_same_in_both_modes_of_e(&program[1..].join("\n"));
        }
        let (count, order) = assert_same_print(&program.join("\n"));
        deposits += count;
        reordered += usize::from(order);
    }
    assert!(
        deposits > 4000 && reordered > 100,
        "{deposits} deposits, {reordered} programs reordered"
    );
}

#[test]
fn jump_targets_and_subprograms_are_copied() {
    for source in [
        "G21 G90 G17 G94\nG0 X0 Y0 Z5\nM97 P100\nM30\nN100 G1 X5 F100\nM99\n",
        "G90\nG0 X0 Y0 Z5\nG91\nM98 P100\nM98 P100\nG90\nG0 Z5\nM30\nO100\nG1 X5 F100\nM99\n",
        // the subprogram leaves its own modes behind, and its motion command
        "G21 G90\nG0 X0 Y0 Z5\nG1 X1 F100\nM98 P7\nG21 G90\nX0 Z1\nM30\nO7\nG0 Y5\nM99\n",
        "G21 G90\nG0 X0 Y0 Z5\nM98 P100\nG1 X5 F100\nG1 X6\nM30\nO100\nG91\nG20\nM99\n",
        "G21 G90\nG0 X0 Y0 Z5\nG93\nM98 P100\nM30\nO100\nG21 G90 G17\nG1 X5 F4\nG1 X6 F4\nM99\n",
    ] {
        assert_survives(source);
        let out = rewrite_safe(source, &params(FirmwareFlavor::Rs274)).unwrap();
        for line in source.lines().filter(|l| l.starts_with(['N', 'O'])) {
            assert!(out.iter().any(|written| written == line), "{line}: {out:?}");
        }
    }
    // A program number at the top is no reason to copy the whole file.
    let out = rewrite_safe(
        "O1234\nG21 G90 G17\nN10 G0 X0 Y0 Z5\nN20 G1 X5 F100\nN30 G1 X9\nM30\n",
        &params(FirmwareFlavor::Haas),
    )
    .unwrap();
    assert!(out.contains(&"G1 F100 X9".to_string()), "{out:?}");
    // After a call, a program that restates its modes is rewritten again.
    let source =
        "G21 G90\nM83\nM98 P\"start.g\"\nG21 G90\nM83\nG1 X0 Y0 Z1 F600\nG1 X5 E1\nG1 X10 E1\n";
    assert_survives(source);
    let out = rewrite_safe(source, &EmitParams::default()).unwrap();
    assert!(out.contains(&"G1 X10 E2".to_string()), "{out:?}");
}

/// A jump may go to an earlier line, so what the next lines of the text need is not enough.
#[test]
fn a_jump_finds_the_motion_command_and_extruder_the_source_left() {
    assert_survives("G20 G90\nG0 X0 Y0 Z5 F900\nG0 X1\nM97 P8\nM30\nN8 X5\nM99\n");
    assert_survives(
        "M97 P20\nM30\nN10 X5\nM99\nN20 G20 G90\nG17\nG0 X0 Y0 Z5 F900\nG0 X1\nM97 P10\nM99\n",
    );
    let source = "M97 P20\nN10 G1 X20 E2\nM30\nN20 G21 G90\nM82\nG92 E0\nG1 X0 Y0 Z1 F600\n\
                  G1 X10 E1\nM97 P10\n";
    let out = rewrite(source, &EmitParams::default(), OptimizeMode::Max).unwrap();
    let jump = out.iter().position(|line| line == "M97 P10").unwrap();
    assert!(out[..jump].contains(&"G92 E1".to_string()), "{out:?}");
}

#[test]
fn words_of_printer_commands_and_messages_are_not_motion_or_modes() {
    for source in [
        "M83\nG1 X1 Y1 Z1 F600\nM106 P0 S1 X0.8\nG1 X2 E1\nM107 X1\nG1 X3 E1\nM221 S90 X5\nG1 X4 E1\n",
        "M83\nG1 X1 Y1 Z1 F600\nM106 S1 B0.5\nM109 S200 B230\nG1 X4 E1\n",
        "M83\nG1 X1 Y1 Z1 F600\nM221 S90 T1\nG1 X4 E1\nG1 X5 E1\n",
    ] {
        let rewritten = rewrite_safe(source, &EmitParams::default()).expect("import");
        for controller in CONTROLLERS.into_iter().filter(|c| !c.cnc) {
            same_motion_on(controller, &lines(source), &rewritten).unwrap();
        }
    }
    for text in [
        "M117 G91",
        "M118 E1 G20 X5",
        "M23 G91",
        "M28 G20",
        "M30 G91",
        "M16 G91",
        "M810 G91",
    ] {
        let source = format!("G90\nG1 X0 Y0 Z5 F100\n{text}\nG1 X5\nG1 X6\n");
        let toolpath = import_gcode(&source, &GcodeImportParams::default()).expect(text);
        let x: Vec<f64> = toolpath
            .segments
            .iter()
            .map(|s| s.end[0].unwrap().value())
            .collect();
        assert_eq!(x, [0.0, 5.0, 6.0], "{text}");
        let out = rewrite_safe(&source, &EmitParams::default()).unwrap();
        assert!(
            !out.contains(&"G91".to_string()) && !out.contains(&"G20".to_string()),
            "{out:?}"
        );
    }
}

#[test]
fn a_comment_in_parentheses_hides_nothing() {
    let program = |line: &str| format!("G21 G90 G17\nG0 X0 Y0 Z5\n{line}\nG1 X5 F100\nG1 X9 Y0\n");
    let rewritten = |source: &str| {
        assert_survives(source);
        rewrite_safe(source, &params(FirmwareFlavor::Rs274)).unwrap()
    };
    for line in [
        "G54 (USE G55 FOR OP 2)",
        "M8 (SEE G54)",
        "G80 (CANCEL G81)",
        "M30 (END)",
        "M38 (low gear)",
        "N5 M38 (low gear)",
        "M38 (low gear) (G91)",
        "M38 (low; G91)",
        "M0 (THEN M97 P100)",
        "M8 (SEE G54) ; (G91",
    ] {
        let out = rewritten(&program(line));
        assert!(out.contains(&"G1 F100 X5".to_string()), "{line}: {out:?}");
        assert!(out.contains(&line.to_string()), "{line}: {out:?}");
    }
    // A word beside the comment is read, and so is all the text of a comment that is not one.
    for line in [
        "M38 (low gear) G91",
        "M38 G91 (low gear)",
        "M8 (COOLANT) G91",
        "M8 (A;B) G91",
        "M8 (5*3) G91",
        "M38 (low G91",
        "M38 (low",
        "M8 (OPEN G91",
        "M8 (OPEN ; G91",
        "M8 (A (B) G91)",
    ] {
        let out = rewritten(&program(line));
        assert!(
            out.ends_with(&lines("G1 X5 F100\nG1 X9 Y0")),
            "{line}: {out:?}"
        );
    }
}

/// Printer firmware has no comments in parentheses, and some of it obeys every command on a line.
#[test]
fn parentheses_are_text_in_a_program_that_prints() {
    for (setup, bead) in [("M83", " E1"), ("M104 S200", ""), ("M82", "")] {
        for line in ["M8 (SEE G91)", "M38 (low gear)", "M8 (A;B) G91"] {
            let source = format!("G21 G90 G17\n{setup}\nG0 X0 Y0 Z5\n{line}\nG1 X5{bead} F100\n");
            assert_survives(&source);
            let out = rewrite_safe(&source, &EmitParams::default()).unwrap();
            assert_eq!(*out.last().unwrap(), format!("G1 X5{bead} F100"), "{line}");
        }
    }
}

/// On a printer the rest of these lines is a file name. On a mill it is a mode change, and nothing in
/// the file says which it is.
#[test]
fn modes_hidden_in_the_text_of_a_command_are_unknown() {
    for hidden in [
        "M38 G91",
        "M38 G20",
        "M36 G93",
        "M38 G41 D1",
        "M23 G18",
        "M16 G90 G91",
        "M20 G91.1 G91",
        "M28 G91",
        "M32 G20",
        "N5 M38 G91",
        "G28 X G91",
        "M1002 G91 judge_flag",
    ] {
        let source =
            format!("G21 G90 G17\nG0 X0 Y0 Z5\n{hidden}\nG1 X5 F100\nG1 X9\nG2 X13 Y0 I2 J0\n");
        assert_survives(&source);
        let out = rewrite_safe(&source, &params(FirmwareFlavor::Rs274)).unwrap();
        assert!(
            out.ends_with(&lines("G1 X5 F100\nG1 X9\nG2 X13 Y0 I2 J0")),
            "{hidden}: {out:?}"
        );
    }
    // Nothing is hidden here, and nothing after it needs copying.
    for harmless in [
        "M38",
        "N5 M38",
        "M117 G91",
        "M118 G20",
        "G28 X Y",
        "M1002 judge_flag g39_x",
    ] {
        let source = format!("G21 G90 G17\nG0 X0 Y0 Z5\n{harmless}\nG1 X5 F100\nG1 X9\n");
        let out = rewrite_safe(&source, &params(FirmwareFlavor::Rs274)).unwrap();
        assert!(
            out.iter().any(|line| line.starts_with("G1 F100 X")),
            "{harmless}: {out:?}"
        );
    }
    // Once the file states its modes again it is rewritten again.
    let source = "G21 G90 G17\nG0 X0 Y0 Z5\nM38 G91\nG21 G90 G17 G94 G40\nG1 X5 F100\nG1 X9\n";
    assert_survives(source);
    let out = rewrite_safe(source, &params(FirmwareFlavor::Rs274)).unwrap();
    assert!(
        out.contains(&"G1 X9".to_string()) && out.contains(&"G1 F100 X5".to_string()),
        "{out:?}"
    );
}

#[test]
fn motion_under_cutter_compensation_is_copied() {
    for source in [
        "G21 G90\nG0 X0 Y0 Z5\nG41 D1\nG1 X5 F100\nG1 X6 Y6\nG40\nG0 X0 Y0 Z5\nG0 X1\n",
        // `G41` with an axis word moves under the command before it
        "G20 G90\nG0 X0 Y0 Z5 F900\nG0 X1\nG41 D1 X5\nG1 X6 F9\n",
        "G20 G90\nG0 X0 Y0 F900\nG3 X6 Y0 I3 J0\nG41 D1 X5\n",
    ] {
        assert_survives(source);
    }
}

#[test]
fn an_arc_continued_by_a_copied_line_is_copied_with_it() {
    let source = "G20 G90\nG0 X0 Y0 Z5\nG1 X1 F100\nG2 X3 Y0 I1 J0\nX5 Y0 I1 J0 M8\nG0 Z9\n";
    assert_survives(source);
    let out = rewrite_safe(source, &params(FirmwareFlavor::Rs274)).unwrap();
    assert!(out.contains(&"G1 F2540 X25.4".to_string()), "{out:?}");
}

#[test]
fn a_dwell_without_a_modelled_time_is_reported() {
    let imported =
        import_gcode_with_map("G1 X1\nG4 X2\nG1 X3\n", &GcodeImportParams::default()).unwrap();
    let reported: Vec<_> = imported
        .unmodeled_commands
        .iter()
        .map(|c| (c.source_line, c.command.as_str()))
        .collect();
    assert_eq!(reported, [(2, "G4")]);
}
