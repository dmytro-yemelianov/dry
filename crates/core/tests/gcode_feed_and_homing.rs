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

#[derive(Debug, Clone, PartialEq)]
struct Event {
    line: usize,
    /// Machine coordinates before and after, in millimetres.
    from: [f64; 3],
    to: [f64; 3],
    rapid: bool,
    /// `Some((clockwise, i, j))` for an arc.
    arc: Option<(bool, f64, f64)>,
    extruded: f64,
    feed: Option<f64>,
}

struct Machine {
    /// Position in the active work frame; `offset` maps it to machine coordinates.
    pos: [f64; 3],
    offset: [f64; 3],
    e: f64,
    flow: f64,
    feed: Option<f64>,
    inches: bool,
    relative: bool,
    relative_e: bool,
    motion: u8,
    /// How many unknowable lines have run, which seeds the next arbitrary place.
    upheavals: u32,
}

impl Machine {
    fn new() -> Self {
        Machine {
            pos: [1.0, 2.0, 3.0],
            offset: [0.0; 3],
            e: 0.0,
            flow: 1.0,
            feed: None,
            inches: false,
            relative: false,
            relative_e: false,
            motion: 1,
            upheavals: 0,
        }
    }

    fn arbitrary_position(&mut self) {
        self.upheavals += 1;
        let k = f64::from(self.upheavals);
        self.pos = [11.0 + k * 0.37, 23.0 + k * 0.53, 31.0 + k * 0.71];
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

    fn run(&mut self, program: &[String]) -> Vec<Event> {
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
        let has = |letter: char, code: f64| words.contains(&(letter, Some(code)));
        let Some(&(first, first_value)) = words.iter().find(|(l, _)| *l != 'N') else {
            return;
        };
        let code = first_value.unwrap_or(f64::NAN);

        // Firmware macros and everything else this machine does not define: anything may have changed,
        // except the modes the program itself declares.
        const QUIET_M: [f64; 27] = [
            3.0, 4.0, 5.0, 7.0, 8.0, 9.0, 73.0, 82.0, 83.0, 104.0, 106.0, 107.0, 109.0, 117.0,
            118.0, 140.0, 190.0, 201.0, 203.0, 204.0, 205.0, 220.0, 221.0, 400.0, 900.0, 105.0,
            115.0,
        ];
        let known = match first {
            'G' => [
                0.0, 1.0, 2.0, 3.0, 4.0, 17.0, 20.0, 21.0, 28.0, 53.0, 54.0, 90.0, 91.0, 92.0,
            ]
            .contains(&code),
            'M' => QUIET_M.contains(&code) && !(code == 221.0 && value('S').is_none()),
            'F' | 'S' | 'X' | 'Y' | 'Z' | 'E' | 'I' | 'J' => true,
            _ => false,
        };
        if !known {
            self.arbitrary_position();
            let k = f64::from(self.upheavals);
            self.feed = Some(777.0 + k);
            self.e = 1000.0 + k;
            return;
        }

        if has('G', 20.0) {
            self.inches = true;
        }
        if has('G', 21.0) {
            self.inches = false;
        }
        if has('G', 90.0) {
            self.relative = false;
        }
        if has('G', 91.0) {
            self.relative = true;
        }
        if has('M', 82.0) {
            self.relative_e = false;
        }
        if has('M', 83.0) {
            self.relative_e = true;
        }
        if has('M', 221.0) {
            self.flow = value('S').unwrap() / 100.0;
        }
        let scale = if self.inches { 25.4 } else { 1.0 };
        if let Some(feed) = value('F') {
            self.feed = Some(feed * scale);
        }
        if has('G', 54.0) {
            // A work offset nobody in the file states.
            self.offset = [100.0, 200.0, 300.0];
            self.arbitrary_position();
            return;
        }
        if has('G', 28.0) {
            self.arbitrary_position();
            return;
        }
        if has('G', 92.0) {
            for (axis, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                if let Some(v) = value(letter) {
                    self.offset[axis] += self.pos[axis] - v * scale;
                    self.pos[axis] = v * scale;
                }
            }
            if let Some(v) = value('E') {
                self.e = v * scale;
            }
            return;
        }
        for motion in 0..4u8 {
            if has('G', f64::from(motion)) {
                self.motion = motion;
            }
        }
        if has('G', 4.0) || first == 'M' {
            return;
        }
        let moves = ['X', 'Y', 'Z', 'E', 'I', 'J']
            .into_iter()
            .any(|letter| value(letter).is_some());
        if !moves {
            return;
        }
        let from = self.machine_position();
        let machine_frame = has('G', 53.0);
        for (axis, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
            if let Some(v) = value(letter) {
                let v = v * scale;
                self.pos[axis] = if machine_frame {
                    v - self.offset[axis]
                } else if self.relative {
                    self.pos[axis] + v
                } else {
                    v
                };
            }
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
        let arc = (self.motion >= 2).then(|| {
            (
                self.motion == 2,
                value('I').unwrap_or(0.0) * scale,
                value('J').unwrap_or(0.0) * scale,
            )
        });
        let to = self.machine_position();
        if from == to && extruded == 0.0 && arc.is_none() {
            return;
        }
        events.push(Event {
            line: number,
            from,
            to,
            rapid: self.motion == 0,
            arc,
            extruded,
            feed: self.feed,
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
    let before = Machine::new().run(source);
    let after = Machine::new().run(rewritten);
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
            match (want.arc, got.arc) {
                (None, None) => {}
                (Some((cw, i, j)), Some((cw2, i2, j2)))
                    if cw == cw2 && close([i, j, 0.0], [i2, j2, 0.0]) => {}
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
            if want.arc.is_some() {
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
        .map(|span| {
            if span.verbatim {
                span.toolpath
            } else {
                apply_safe_gated(&span.toolpath, &Contracts::default()).toolpath
            }
        })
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
