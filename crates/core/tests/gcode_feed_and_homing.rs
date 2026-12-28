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
    apply_safe_gated, emit_stream, import_gcode, import_gcode_with_map, Contracts, EmitParams,
    FirmwareFlavor, GcodeImportParams, Toolpath,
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
}

const CONTROLLERS: [Controller; 5] = [
    Controller {
        cnc: true,
        disturbs: true,
        bare_g92_zeroes: false,
    },
    Controller {
        cnc: true,
        disturbs: false,
        bare_g92_zeroes: false,
    },
    Controller {
        cnc: false,
        disturbs: true,
        bare_g92_zeroes: true,
    },
    Controller {
        cnc: false,
        disturbs: false,
        bare_g92_zeroes: true,
    },
    Controller {
        cnc: false,
        disturbs: false,
        bare_g92_zeroes: false,
    },
];

/// The modal condition a move runs in, all of which must survive a rewrite.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Condition {
    spindle: (i32, f64),
    coolant: i32,
    /// 93, 94 or 95.
    feed_mode: i32,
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
            },
            upheavals: 0,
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

    fn run(mut self, program: &[String]) -> Vec<Event> {
        let mut events = Vec::new();
        for (index, line) in program.iter().enumerate() {
            self.step(index + 1, line, &mut events);
        }
        events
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
                ('G', 200 | 210) => self.inches = tenths == 200,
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
                ('M', 2210) if value('S').is_some() => self.flow = value('S').unwrap() / 100.0,
                // Settings and messages whose parameters are their own.
                (
                    'M',
                    1040 | 1060 | 1070 | 1090 | 1400 | 1900 | 730 | 2200 | 4000 | 1050 | 1150,
                ) => {}
                ('M', 1170 | 1180 | 2010 | 2030 | 2040 | 2050 | 9000) => firmware = true,
                ('T', _) if firmware => {}
                ('G' | 'M' | 'T', _) => {
                    self.upheaval();
                    return;
                }
                _ => {}
            }
        }
        if firmware {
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
                self.e += v;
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
        .map(|span| apply_safe_gated(&span.toolpath, &Contracts::default()).toolpath)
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
        let spans = imported.rewrite_spans();
        let rewritten: usize = spans.iter().map(|s| s.span.segment_count).sum();
        let kept = imported.toolpath.segments.len() - rewritten;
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
    for case in 0..2500 {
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
            program.push(match random.below(34) {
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
                ][random.below(7) as usize]
                    .to_string(),
                32 => format!("M106 S{}", random.below(200)),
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
