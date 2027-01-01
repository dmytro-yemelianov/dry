//! A complete file for a printer: what it holds, and that the machine state reads it back as the IR.

use dry_core::complete::{complete_file, read_back, CompleteError, CompleteFile};
use dry_core::ir::{Segment, SegmentKind};
use dry_core::profile::GcodeProcedure;
use dry_core::resolve::Op;
use dry_core::units::Length;
use dry_core::{resolve_checked, Design, Profile, ResolveParams, Toolpath};

const FIRMWARES: [&str; 3] = ["klipper", "marlin", "duet"];
/// What the writer rounds off a number.
const ROUNDING: f64 = 0.0000005;

fn read(path: &str) -> String {
    let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The profile of the example for another firmware. RepRapFirmware pushes no filament while no tool is selected, so its
/// start begins with `T0`.
fn profile(flavor: &str) -> Profile {
    let mut profile =
        Profile::from_json(&read("spec/examples/profiles/ender3-pla-marlin.json")).unwrap();
    profile.firmware.flavor = Some(flavor.to_string());
    if flavor == "duet" {
        let mut start = vec!["T0".to_string()];
        start.extend(profile.start_gcode.as_ref().unwrap().to_lines());
        profile.start_gcode = Some(GcodeProcedure::Lines(start));
    }
    profile
}

fn with_start(mut profile: Profile, lines: &[&str]) -> Profile {
    let lines = lines.iter().map(|line| line.to_string()).collect();
    profile.start_gcode = Some(GcodeProcedure::Lines(lines));
    profile
}

fn ir(name: &str) -> Toolpath {
    let fixture: serde_json::Value =
        serde_json::from_str(&read(&format!("conformance/gcode/{name}.json"))).unwrap();
    serde_json::from_value(fixture["ir"].clone()).unwrap()
}

/// With a bead of 0.6 by 0.2 mm.
fn design_ir(ops: &[Op]) -> Toolpath {
    let mut design = Design::new().geometry(0.6, 0.2);
    design.ops.extend(ops.to_vec());
    resolve_checked(&design, &ResolveParams::default()).unwrap()
}

fn extruder_on() -> Op {
    Op::Extruder { on: true }
}

fn to(x: f64, y: f64) -> Op {
    Op::Move {
        x: Some(x),
        y: Some(y),
        z: Some(0.2),
    }
}

/// From (10, 0) to (0, 10) about the origin, counter-clockwise.
fn quarter_arc() -> Op {
    arc([0.0, 10.0], false)
}

/// About the origin to this point.
fn arc([x, y]: [f64; 2], clockwise: bool) -> Op {
    Op::Arc {
        cx: 0.0,
        cy: 0.0,
        x: Some(x),
        y: Some(y),
        z: None,
        clockwise,
    }
}

fn manual(text: &str) -> Segment {
    let ops = [Op::ManualGcode {
        text: text.to_string(),
    }];
    design_ir(&ops).segments.remove(0)
}

fn with_manual_gcode_first(mut toolpath: Toolpath, text: &str) -> Toolpath {
    toolpath.segments.insert(0, manual(text));
    toolpath
}

fn filament(toolpath: &Toolpath) -> f64 {
    toolpath.segments.iter().map(|s| s.filament.value()).sum()
}

fn length(toolpath: &Toolpath) -> f64 {
    let prints = toolpath.segments.iter().filter(|s| !s.travel);
    prints.map(|s| s.length.value()).sum()
}

/// The line and the text of a refusal by the read-back.
fn refusal<T>(result: Result<T, CompleteError>) -> (usize, String) {
    match result {
        Err(CompleteError::ReadBack { line, what }) => (line, what),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("it was accepted"),
    }
}

#[test]
fn a_complete_file_has_start_modes_motion_and_end() {
    let p = profile("marlin");
    let f = complete_file(&ir("square"), &p).unwrap();
    let start = p.start_gcode.as_ref().unwrap().to_lines();
    let end = p.end_gcode.as_ref().unwrap().to_lines();
    assert_eq!(&f.lines[..start.len()], &start[..]);
    assert_eq!(
        &f.lines[start.len()..start.len() + 4],
        ["G90", "G21", "M83", "; design motion, written by Dry"]
    );
    assert_eq!(&f.lines[f.lines.len() - end.len()..], &end[..]);
    // The line after the last one of the design.
    assert_eq!(f.lines[f.design_lines.1], "; end of design motion");
    // square.json has 5 expected lines.
    assert_eq!(f.design_lines.1 - f.design_lines.0 + 1, 5);
    let fixture: serde_json::Value =
        serde_json::from_str(&read("conformance/gcode/square.json")).unwrap();
    let motion = &f.lines[f.design_lines.0 - 1..f.design_lines.1];
    assert_eq!(serde_json::json!(motion), fixture["expected"]);
}

#[test]
fn the_file_reads_back_as_the_ir_on_every_firmware() {
    for flavor in FIRMWARES {
        let tp = ir("square");
        let f = complete_file(&tp, &profile(flavor)).unwrap();
        let sum = filament(&tp);
        assert!((f.facts.filament - sum).abs() < 5.0 * ROUNDING, "{flavor}");
        assert!((f.facts.filament - 1.996).abs() < 0.001, "{flavor}");
        assert_eq!(f.facts.printed_length, 40.0, "{flavor}");
        assert_eq!(
            f.facts.extents,
            [[0.0, 10.0], [0.0, 10.0], [0.2, 0.2]],
            "{flavor}"
        );
        // Only where the head was before the first move is not known.
        assert_eq!(f.moves.len(), 5, "{flavor}");
        assert_eq!(f.moves[0].start, [None; 3], "{flavor}");
        for (n, one) in f.moves.iter().enumerate() {
            assert_eq!(one.line, f.design_lines.0 + n, "{flavor}");
            assert!(one.end.iter().all(Option::is_some), "{flavor}");
            assert!(one.filament.is_some(), "{flavor}");
            assert_eq!(one.feedrate, Some(1000.0), "{flavor}");
        }
    }
}

#[test]
fn a_file_without_m83_does_not_read_back() {
    // The start of the example states M83 itself, so this one does not.
    let (tp, p) = (ir("square"), with_start(profile("marlin"), &["G28"]));
    let f = complete_file(&tp, &p).unwrap();
    let mut lines = f.lines.clone();
    let at = lines.iter().position(|l| l == "M83").unwrap();
    lines.remove(at);
    assert!(!lines.contains(&"M83".to_string()));
    let shifted = (f.design_lines.0 - 1, f.design_lines.1 - 1);
    let (line, what) = refusal(read_back(&lines, p.stated_flavor().unwrap(), &tp, shifted));
    // In M82 the second bead of the same length pushes nothing.
    assert_eq!(line, shifted.0 + 2);
    assert!(what.contains("filament") && what.contains(" 0"), "{what}");
}

#[test]
fn a_verbatim_line_that_changes_a_mode_is_caught() {
    for (mode, wrong) in [("M82", "the filament of"), ("G91", "X at the end of")] {
        let tp = with_manual_gcode_first(ir("square"), mode);
        let (_, what) = refusal(complete_file(&tp, &profile("marlin")));
        assert!(what.starts_with(wrong), "{mode}: {what}");
    }
}

#[test]
fn a_verbatim_line_that_moves_is_caught() {
    let tp = with_manual_gcode_first(ir("square"), "G1 X50 Y50 Z5 F3000");
    let f = refusal(complete_file(&tp, &profile("marlin")));
    assert!(f.1.contains("X"), "{}", f.1);
    let mut tp = ir("square");
    tp.segments.push(manual("G1 X50"));
    let (_, what) = refusal(complete_file(&tp, &profile("marlin")));
    assert!(what.contains("not in the design"), "{what}");
}

#[test]
fn a_move_to_another_place_is_caught() {
    let (tp, p) = (ir("square"), profile("marlin"));
    let f = complete_file(&tp, &p).unwrap();
    let mut lines = f.lines.clone();
    let at = f.design_lines.0;
    assert_eq!(lines[at], "G1 X10 E0.498902");
    lines[at] = "G1 X10.000001 E0.498902".to_string();
    let read = read_back(&lines, p.stated_flavor().unwrap(), &tp, f.design_lines);
    let (line, what) = refusal(read);
    assert_eq!(line, at + 1);
    assert!(what.contains("X at the end"), "{what}");
    // The start moves the origin, so the whole design would be printed beside its place.
    let start = ["G28", "G90", "G1 X0 Y0 Z5 F3000", "G92 X5"];
    let (_, what) = refusal(complete_file(&tp, &with_start(p, &start)));
    assert!(what.contains("X at the end"), "{what}");
}

#[test]
fn a_design_that_begins_elsewhere_than_the_start_ends_is_caught() {
    let mut tp = ir("square");
    tp.segments.remove(0); // now its first move begins at (0, 0, 0.2), says the IR
    let from = |place: &str| {
        let p = with_start(profile("marlin"), &["G28", "G90", place]);
        complete_file(&tp, &p)
    };
    from("G1 X0 Y0 Z0.2 F3000").unwrap();
    let (_, what) = refusal(from("G1 X5 Y0 Z0.2 F3000"));
    assert!(what.contains("X at the start"), "{what}");
}

#[test]
fn a_start_that_leaves_the_filament_unknown_is_refused() {
    let no_tool = with_start(profile("duet"), &["G28"]);
    let (_, what) = refusal(complete_file(&ir("square"), &no_tool));
    assert!(what.contains("tool"), "{what}");
}

#[test]
fn plain_commands_after_a_macro_make_the_start_known_again() {
    let start = |more: &[&str]| {
        let lines: Vec<_> = ["START_PRINT BED=60"].iter().chain(more).copied().collect();
        complete_file(&ir("square"), &with_start(profile("klipper"), &lines))
    };
    let (_, what) = refusal(start(&[]));
    assert!(what.contains("a macro may do anything"), "{what}");
    let plain = [
        "SET_GCODE_OFFSET X=0 Y=0 Z=0",
        "G28",
        "M220 S100",
        "M221 S100",
    ];
    start(&plain).unwrap();
    // M220 S100 is what states the speed.
    let (_, what) = refusal(start(&[plain[0], plain[1], plain[3]]));
    assert!(what.contains("feedrate"), "{what}");
}

#[test]
fn only_the_first_move_may_start_where_nobody_knows() {
    let mut tp = design_ir(&[extruder_on(), to(0.0, 0.0), to(10.0, 0.0)]);
    let mut next = design_ir(&[Op::Move {
        x: Some(5.0),
        y: Some(5.0),
        z: Some(3.0),
    }]);
    tp.segments.push(manual("G28"));
    tp.segments.append(&mut next.segments);
    let (_, what) = refusal(complete_file(&tp, &profile("marlin")));
    assert!(what.contains("X at the start"), "{what}");
}

#[test]
fn a_printing_arc_reads_back() {
    for flavor in FIRMWARES {
        let tp = design_ir(&[extruder_on(), to(10.0, 0.0), quarter_arc()]);
        let f = complete_file(&tp, &profile(flavor)).unwrap();
        assert!(f.lines.iter().any(|l| l.starts_with("G3 ")), "{flavor}");
        assert!(filament(&tp) > 0.1);
        assert!((f.facts.filament - filament(&tp)).abs() < ROUNDING);
        assert!((f.facts.printed_length - length(&tp)).abs() < 1e-9);
        assert_eq!(f.facts.extents, [[0.0, 10.0], [0.0, 10.0], [0.2, 0.2]]);
    }
}

#[test]
fn the_extents_of_an_arc_are_those_of_its_curve() {
    let facts = |end, clockwise| {
        let tp = design_ir(&[extruder_on(), to(10.0, 0.0), arc(end, clockwise)]);
        let facts = complete_file(&tp, &profile("marlin")).unwrap().facts;
        let (read, wanted) = (facts.printed_length, length(&tp));
        assert!((read - wanted).abs() < 1e-9, "{read} {wanted}");
        facts.extents
    };
    let z = [0.2, 0.2];
    // The long way round, the whole circle, and half of it on either side.
    assert_eq!(facts([0.0, 10.0], true), [[-10.0, 10.0], [-10.0, 10.0], z]);
    assert_eq!(facts([10.0, 0.0], false), [[-10.0, 10.0], [-10.0, 10.0], z]);
    assert_eq!(facts([-10.0, 0.0], false), [[-10.0, 10.0], [0.0, 10.0], z]);
    assert_eq!(facts([-10.0, 0.0], true), [[-10.0, 10.0], [-10.0, 0.0], z]);
}

#[test]
fn an_arc_that_turns_otherwise_than_in_the_design_is_caught() {
    let tp = design_ir(&[extruder_on(), to(10.0, 0.0), quarter_arc()]);
    let p = profile("marlin");
    let f = complete_file(&tp, &p).unwrap();
    for (from, to, why) in [("G3 ", "G2 ", "clockwise"), ("I-10", "I-11", "centre")] {
        let mut lines = f.lines.clone();
        let line = f.design_lines.1;
        assert!(lines[line - 1].contains(from));
        lines[line - 1] = lines[line - 1].replace(from, to);
        let read = read_back(&lines, p.stated_flavor().unwrap(), &tp, f.design_lines);
        let (at, what) = refusal(read);
        assert_eq!(at, line);
        assert!(what.contains(why), "{what}");
    }
}

#[test]
fn an_arc_outside_the_plane_xy_is_refused() {
    let tp = design_ir(&[extruder_on(), to(10.0, 0.0), quarter_arc()]);
    let tp = with_manual_gcode_first(tp, "G18");
    let (_, what) = refusal(complete_file(&tp, &profile("duet")));
    assert!(what.contains("plane XY"), "{what}");
    // Only some builds of Marlin have G18, so nobody knows the plane.
    refusal(complete_file(&tp, &profile("marlin")));
}

#[test]
fn a_segment_that_rounds_to_no_move_is_no_difference() {
    let ops = [
        extruder_on(),
        to(0.0, 0.0),
        to(10.0, 0.0),
        to(10.0000001, 0.0), // X10 again, and no filament
        to(10.0000001, 10.0),
    ];
    let mut tp = design_ir(&ops);
    // A segment to where the head is: a line with no word but `E0`.
    let mut stays = tp.segments[2].clone();
    (stays.start, stays.filament) = (stays.end, Length::ZERO);
    tp.segments.insert(3, stays);
    let f = complete_file(&tp, &profile("marlin")).unwrap();
    let design = &f.lines[f.design_lines.0 - 1..f.design_lines.1];
    assert_eq!(design[2..4], ["G1 X10 E0", "G1 E0"]);
    assert_eq!(f.design_lines.1 - f.design_lines.0 + 1, 5);
    assert_eq!(f.moves.len(), 3);
}

#[test]
fn an_arc_from_where_nobody_knows_is_refused() {
    let off = Op::Extruder { on: false };
    let ops = [
        off,
        to(10.0, 0.0),
        quarter_arc(),
        extruder_on(),
        to(0.0, 20.0),
    ];
    let mut tp = design_ir(&ops);
    tp.segments.remove(0); // the IR says from where the arc goes, and the file does not
    let (_, what) = refusal(complete_file(&tp, &profile("marlin")));
    assert!(what.contains("X at the start of the arc"), "{what}");
}

#[test]
fn a_dwell_and_a_comment_are_no_moves() {
    let mut tp = ir("square");
    tp.segments.insert(2, manual("; half way"));
    let dwell = design_ir(&[Op::Dwell { seconds: 1.0 }]).segments.remove(0);
    assert_eq!(dwell.kind, SegmentKind::Dwell);
    tp.segments.insert(3, dwell);
    let f = complete_file(&tp, &profile("marlin")).unwrap();
    assert_eq!(f.design_lines.1 - f.design_lines.0 + 1, 7);
    assert_eq!(f.moves.len(), 5);
}

#[test]
fn filament_pushed_in_place_counts_as_filament_only() {
    let more = Op::Unretract {
        distance: Some(2.0),
        speed: Some(1800.0),
    };
    let tp = design_ir(&[extruder_on(), to(0.0, 0.0), to(10.0, 0.0), more.clone()]);
    let facts = complete_file(&tp, &profile("marlin")).unwrap().facts;
    assert!((facts.filament - filament(&tp)).abs() < 2.0 * ROUNDING);
    assert!(facts.filament > 2.0);
    assert_eq!(facts.printed_length, 10.0);
    let in_place = design_ir(&[to(0.0, 0.0), more]);
    assert!(matches!(
        complete_file(&in_place, &profile("marlin")),
        Err(CompleteError::Empty)
    ));
}

#[test]
fn a_number_half_way_between_two_written_ones_is_no_difference() {
    // 9.1234565 is written with one decimal less; between binary numbers the difference may be a hair above the half.
    for n in 0..700 {
        let x = 8.0 + f64::from(n) * 0.01 + 0.0000005;
        let tp = design_ir(&[extruder_on(), to(0.0, 0.0), to(x, 0.0)]);
        complete_file(&tp, &profile("marlin")).unwrap();
    }
}

#[test]
fn a_design_line_that_is_missing_is_caught() {
    let (tp, p) = (ir("square"), profile("marlin"));
    let f = complete_file(&tp, &p).unwrap();
    let mut lines = f.lines.clone();
    lines.remove(f.design_lines.1 - 1);
    let shorter = (f.design_lines.0, f.design_lines.1 - 1);
    let (_, what) = refusal(read_back(&lines, p.stated_flavor().unwrap(), &tp, shorter));
    assert!(what.contains("not in the file"), "{what}");
}

/// The line and the word of a command that the firmware refuses.
fn refused(result: Result<CompleteFile, CompleteError>) -> (usize, String) {
    match result {
        Err(CompleteError::Refused { line, word }) => (line, word),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refused_command_is_named_wherever_it_stands() {
    // Klipper ends the print at a word without its number, RepRapFirmware leaves the command out.
    for (flavor, bad, why) in [
        ("klipper", "G1 X", "no number behind X"),
        ("klipper", "M104 S", "no number behind S"),
        ("duet", "M104 S", "no number behind S"),
        ("duet", "G1 X", "no number behind X"),
    ] {
        let mut p = profile(flavor);
        let good = complete_file(&ir("square"), &p).unwrap();
        p.end_gcode = Some(GcodeProcedure::Lines(vec![bad.into(), "M104 S0".into()]));
        let (line, word) = refused(complete_file(&ir("square"), &p));
        assert_eq!(line, good.design_lines.1 + 2, "{flavor} {bad}");
        assert_eq!(word, why, "{flavor} {bad}");
        // Also if nothing stands behind it.
        p.end_gcode = Some(GcodeProcedure::Lines(vec!["M104 S0".into(), bad.into()]));
        refused(complete_file(&ir("square"), &p));
        let p = with_start(profile(flavor), &["T0", "G28", bad]);
        assert_eq!(refused(complete_file(&ir("square"), &p)), (3, why.into()));
        let tp = with_manual_gcode_first(ir("square"), bad);
        let (line, _) = refused(complete_file(&tp, &profile(flavor)));
        assert_eq!(line, good.design_lines.0, "{flavor} {bad}");
    }
}

#[test]
fn a_command_may_end_the_print_only_as_the_last_one() {
    for (flavor, stop) in [("klipper", "M112"), ("marlin", "M112"), ("duet", "M0")] {
        let with_end = |lines: &[&str]| {
            let mut p = profile(flavor);
            let lines = lines.iter().map(|line| line.to_string()).collect();
            p.end_gcode = Some(GcodeProcedure::Lines(lines));
            complete_file(&ir("square"), &p)
        };
        let f = with_end(&["M104 S0", stop, "; the end", ""]).unwrap();
        let (line, word) = refused(with_end(&["M104 S0", stop, "; the end", "M140 S0"]));
        assert_eq!(line, f.design_lines.1 + 3, "{flavor}");
        assert!(word.contains("never run"), "{word}");
        let p = with_start(profile(flavor), &["G28", stop]);
        assert_eq!(refused(complete_file(&ir("square"), &p)).0, 2, "{flavor}");
    }
    // RepRapFirmware runs every command of a line.
    let with_end = |line: &str| {
        let mut p = profile("duet");
        p.end_gcode = Some(GcodeProcedure::Lines(vec![line.to_string()]));
        complete_file(&ir("square"), &p)
    };
    with_end("M104 S0 M0").unwrap();
    refused(with_end("M0 M104 S0"));
}

#[test]
fn a_design_that_leaves_another_mode_behind_is_refused() {
    for flavor in FIRMWARES {
        for (mode, name) in [("G91", "coordinates"), ("M82", "`E`")] {
            let mut tp = ir("square");
            tp.segments.push(manual(mode));
            let mut p = profile(flavor);
            p.end_gcode = Some(GcodeProcedure::Single("G1 X0 Y200 F3000\nM104 S0".into()));
            let (_, what) = refusal(complete_file(&tp, &p));
            assert!(what.contains(name), "{flavor} {mode}: {what}");
            // The end may do so itself, and so may the design if it takes it back.
            tp.segments.push(manual("G90\nM83"));
            complete_file(&tp, &p).unwrap();
        }
    }
    let mut tp = ir("square");
    tp.segments.push(manual("G20"));
    let (_, what) = refusal(complete_file(&tp, &profile("duet")));
    assert!(what.contains("units"), "{what}");
}

#[test]
fn what_the_end_relies_on_is_left_as_the_design_found_it() {
    let every = &FIRMWARES[..];
    for (flavors, left, name) in [
        (every, "G92 X5", "the offset of X"),
        (every, "G92 Z0", "the offset of Z"),
        (every, "M220 S50", "the speed factor"),
        (every, "M221 S90", "the flow factor"),
        (every, "G91", "the mode of the coordinates"),
        (every, "M82", "the mode of `E`"),
        (&["duet"], "G20", "the units"),
        (&["duet"], "G18", "the plane"),
        (&["duet"], "G93", "the meaning of `F`"),
        (&["klipper"], "SET_GCODE_OFFSET Z=0.1", "the offset of Z"),
        (
            &["klipper"],
            "AFTER_PRINT",
            "is not known: a macro may do anything",
        ),
    ] {
        for flavor in flavors {
            let mut tp = ir("square");
            tp.segments
                .push(manual(&format!("; the last\n{left}\n; really")));
            let p = profile(flavor);
            let good = complete_file(&ir("square"), &p).unwrap();
            let (line, what) = refusal(complete_file(&tp, &p));
            assert!(what.contains(name), "{flavor} {left}: {what}");
            assert_eq!(line, good.design_lines.1 + 2, "{flavor} {left}");
        }
    }
    // The line from which it stays so, and not one that was taken back.
    let mut tp = ir("square");
    tp.segments.push(manual("G91\nG90\nG91"));
    let good = complete_file(&ir("square"), &profile("marlin")).unwrap();
    let (line, _) = refusal(complete_file(&tp, &profile("marlin")));
    assert_eq!(line, good.design_lines.1 + 3);
    // The rest is the design's to change, and so is what it takes back or only says again.
    for flavor in FIRMWARES {
        let mut tp = ir("square");
        tp.segments.push(manual(
            "G92 E0\nM104 S0\nM106 S0\nM140 S0\nG1 F600\nM220 S50\nM220 S100\nM221 S90\nM221 S100\nG90\nM83",
        ));
        complete_file(&tp, &profile(flavor)).unwrap();
    }
    // What the design found counts, and not what is usual: here the plane is XZ before and after it.
    let p = with_start(profile("duet"), &["T0", "G28", "G18"]);
    complete_file(&ir("square"), &p).unwrap();
}

#[test]
fn another_speed_than_that_of_the_design_is_caught() {
    for flavor in FIRMWARES {
        let mut tp = ir("square");
        tp.segments.insert(2, manual("G1 F60"));
        let (_, what) = refusal(complete_file(&tp, &profile(flavor)));
        assert!(what.contains("feedrate"), "{flavor}: {what}");
        let p = with_start(profile(flavor), &["T0", "G28", "M220 S50"]);
        if flavor != "klipper" {
            let (_, what) = refusal(complete_file(&ir("square"), &p));
            assert!(what.contains("feedrate"), "{flavor}: {what}");
        }
    }
    let p = with_start(profile("klipper"), &["G28", "M220 S50"]);
    let (_, what) = refusal(complete_file(&ir("square"), &p));
    assert!(what.contains("feedrate"), "{what}");
}

#[test]
fn an_arc_is_a_whole_circle_in_the_file_only_if_it_is_one_in_the_design() {
    for flavor in FIRMWARES {
        let p = profile(flavor);
        // Its ends are written as the same point, and it prints almost nothing.
        let mut design = Design::new().geometry(1.6, 1.0);
        let nothing = arc([10.0, 4.9e-7], false);
        design.ops.extend([
            extruder_on(),
            to(0.0, 0.0),
            to(10.0, -4.9e-7),
            nothing,
            to(20.0, 0.0),
        ]);
        let tp = resolve_checked(&design, &ResolveParams::default()).unwrap();
        let (_, what) = refusal(complete_file(&tp, &p));
        assert!(what.contains("whole circle"), "{flavor}: {what}");
        // Circles whose end is worked out with an angle: it may come out just behind the start or just before it.
        let (mut whole, mut none) = (0, 0);
        for degrees in 0..360 {
            let from = f64::from(degrees).to_radians();
            let end = from + std::f64::consts::TAU;
            let [from, end] = [from, end].map(|a| [10.0 * a.cos(), 10.0 * a.sin()]);
            let circle = [
                extruder_on(),
                to(0.0, 0.0),
                to(from[0], from[1]),
                arc(end, false),
            ];
            let tp = design_ir(&circle);
            let read = complete_file(&tp, &p);
            if tp.segments[2].length.value() > 1.0 {
                let wanted = length(&tp);
                assert!((read.unwrap().facts.printed_length - wanted).abs() < 1e-5);
                whole += 1;
            } else {
                let (_, what) = refusal(read);
                assert!(what.contains("whole circle"), "{flavor}: {what}");
                none += 1;
            }
        }
        assert!(whole > 100 && none > 10, "{whole} {none}");
        // A circle in the design, of which the file leaves only the gap between its rounded ends.
        let (a, b) = (7.0710680, 7.0710684995);
        let ops = [extruder_on(), to(a, b), arc([a + 2e-9, b + 1e-9], false)];
        let (_, what) = refusal(complete_file(&design_ir(&ops), &p));
        assert!(what.contains("whole circle"), "{flavor}: {what}");
    }
}

#[test]
fn a_start_or_an_end_without_a_command_is_none() {
    for nothing in ["", " \n\t\n", "; heat it yourself\n\n ; home it"] {
        let nothing = Some(GcodeProcedure::Single(nothing.to_string()));
        for flavor in FIRMWARES {
            let mut p = profile(flavor);
            p.start_gcode = nothing.clone();
            let read = complete_file(&ir("square"), &p);
            assert!(matches!(read, Err(CompleteError::NoStart)), "{read:?}");
            let mut p = profile(flavor);
            p.end_gcode = nothing.clone();
            let read = complete_file(&ir("square"), &p);
            assert!(matches!(read, Err(CompleteError::NoEnd)), "{read:?}");
        }
    }
}

#[test]
fn the_advice_names_no_macro_where_there_is_none() {
    let p = with_start(profile("duet"), &["G28"]);
    let (_, what) = refusal(complete_file(&ir("square"), &p));
    assert!(what.contains("config.g") && what.contains("T0"), "{what}");
    assert!(!what.contains("macro"), "{what}");
    let p = with_start(profile("marlin"), &["G28", "M600"]);
    let (_, what) = refusal(complete_file(&ir("square"), &p));
    assert!(!what.contains("macro") && !what.contains("T0"), "{what}");
}

#[test]
fn the_nozzle_temperature_is_that_of_the_first_printing_move() {
    for flavor in FIRMWARES {
        let nozzle = |heat: &str| {
            let p = with_start(profile(flavor), &["G28", heat]);
            let p = match flavor {
                "duet" => with_start(p, &["T0", "G28", heat]),
                _ => p,
            };
            complete_file(&ir("square"), &p).unwrap().facts.nozzle
        };
        assert_eq!(nozzle("M109 S210"), Some(210.0), "{flavor}");
        assert_eq!(nozzle("M104 S0"), Some(0.0), "{flavor}");
        assert_eq!(nozzle("; cold"), None, "{flavor}");
    }
}

#[test]
fn an_entry_with_a_line_break_becomes_its_lines() {
    let p = with_start(profile("marlin"), &["; cold\nG28\r\nM82", "", "G92 E0"]);
    let f = complete_file(&ir("square"), &p).unwrap();
    let start = ["; cold", "G28", "M82", "", "G92 E0", "G90"];
    assert_eq!(&f.lines[..6], start);
    assert!(f.lines.iter().all(|line| !line.contains(['\n', '\r'])));
    // Marlin ends a line here, and nothing that reads the file as text does.
    let p = with_start(profile("marlin"), &["G28 ; \rM82"]);
    let (line, what) = refusal(complete_file(&ir("square"), &p));
    assert!(line == 1 && what.contains("carriage return"), "{what}");
}

#[test]
fn what_cannot_be_a_complete_file_is_refused() {
    let mut p = profile("marlin");
    p.start_gcode = None;
    assert!(matches!(
        complete_file(&ir("square"), &p),
        Err(CompleteError::NoStart)
    ));
    let mut p = profile("marlin");
    p.end_gcode = None;
    assert!(matches!(
        complete_file(&ir("square"), &p),
        Err(CompleteError::NoEnd)
    ));
    let mut p = profile("marlin");
    p.firmware.flavor = None;
    for p in [p, profile("grbl")] {
        assert!(matches!(
            complete_file(&ir("square"), &p),
            Err(CompleteError::Firmware(_))
        ));
    }
    let nothing = Toolpath {
        version: 1,
        meta: None,
        segments: vec![],
    };
    for tp in [nothing, design_ir(&[to(0.0, 0.0), to(10.0, 0.0)])] {
        assert!(matches!(
            complete_file(&tp, &profile("marlin")),
            Err(CompleteError::Empty)
        ));
    }
}
