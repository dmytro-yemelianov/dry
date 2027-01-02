//! A complete file for a printer: what it holds, and that the machine state reads it back as the IR.

use dry_core::complete::{
    complete_file, in_effect, read_back, CompleteError, CompleteFile, FileMove,
};
use dry_core::emit::emit_stream;
use dry_core::ir::{Segment, SegmentKind};
use dry_core::profile::GcodeProcedure;
use dry_core::resolve::Op;
use dry_core::units::Length;
use dry_core::{resolve_checked, Design, EmitParams, Profile, ResolveParams, Toolpath};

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

/// Its start also heats the nozzle, as its last command, so that the design need not.
fn heated(mut profile: Profile) -> Profile {
    let mut start = profile.start_gcode.as_ref().unwrap().to_lines();
    start.push("M109 S210".to_string());
    profile.start_gcode = Some(GcodeProcedure::Lines(start));
    profile
}

fn warm(flavor: &str) -> Profile {
    heated(profile(flavor))
}

fn heated_start(profile: Profile, lines: &[&str]) -> Profile {
    heated(with_start(profile, lines))
}

fn ir(name: &str) -> Toolpath {
    let fixture: serde_json::Value =
        serde_json::from_str(&read(&format!("conformance/gcode/{name}.json"))).unwrap();
    serde_json::from_value(fixture["ir"].clone()).unwrap()
}

/// With a bead of 0.6 by 0.2 mm. The first [`line`] begins at the origin, and each ends 10 mm further.
fn design_ir(ops: &[Op]) -> Toolpath {
    let mut design = Design::new().geometry(0.6, 0.2);
    let mut x = 0.0;
    for op in ops {
        if *op != line() {
            design.ops.push(op.clone());
            continue;
        }
        if x == 0.0 {
            design.ops.extend([extruder_on(), to(0.0, 0.0)]);
        }
        x += 10.0;
        design.ops.push(to(x, 0.0));
    }
    resolve_checked(&design, &ResolveParams::default()).unwrap()
}

/// A printed line, which [`design_ir`] puts behind the one before.
fn line() -> Op {
    Op::Move {
        x: None,
        y: None,
        z: None,
    }
}

fn temp(nozzle: f64) -> Op {
    Op::Temperature { nozzle }
}

fn fan(speed: f64) -> Op {
    Op::Fan { speed }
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
    let p = warm("marlin");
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
        let f = complete_file(&tp, &warm(flavor)).unwrap();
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
    let (tp, p) = (ir("square"), heated_start(profile("marlin"), &["G28"]));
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
        let (_, what) = refusal(complete_file(&tp, &warm("marlin")));
        assert!(what.starts_with(wrong), "{mode}: {what}");
    }
}

#[test]
fn a_verbatim_line_that_moves_is_caught() {
    let tp = with_manual_gcode_first(ir("square"), "G1 X50 Y50 Z5 F3000");
    let f = refusal(complete_file(&tp, &warm("marlin")));
    assert!(f.1.contains("X"), "{}", f.1);
    let mut tp = ir("square");
    tp.segments.push(manual("G1 X50"));
    let (_, what) = refusal(complete_file(&tp, &warm("marlin")));
    assert!(what.contains("not in the design"), "{what}");
}

#[test]
fn a_move_to_another_place_is_caught() {
    let (tp, p) = (ir("square"), warm("marlin"));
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
        let p = heated_start(profile("marlin"), &["G28", "G90", place]);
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
        complete_file(&ir("square"), &heated_start(profile("klipper"), &lines))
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
    let (_, what) = refusal(complete_file(&tp, &warm("marlin")));
    assert!(what.contains("X at the start"), "{what}");
}

#[test]
fn a_printing_arc_reads_back() {
    for flavor in FIRMWARES {
        let tp = design_ir(&[extruder_on(), to(10.0, 0.0), quarter_arc()]);
        let f = complete_file(&tp, &warm(flavor)).unwrap();
        assert!(f.lines.iter().any(|l| l.starts_with("G3 ")), "{flavor}");
        assert!(filament(&tp) > 0.1);
        assert!((f.facts.filament - filament(&tp)).abs() < ROUNDING);
        assert!((f.facts.printed_length - length(&tp)).abs() < 1e-9);
        assert_eq!(f.facts.extents, [[0.0, 10.0], [0.0, 10.0], [0.2, 0.2]]);
    }
}

#[test]
fn the_moves_of_a_file_carry_their_arcs() {
    let design: Design = serde_json::from_str(&read("conformance/stage1/arc.json")).unwrap();
    let circle = resolve_checked(&design, &ResolveParams::default()).unwrap();
    for flavor in FIRMWARES {
        let f = complete_file(&circle, &warm(flavor)).unwrap();
        let design = f.design_lines.0..=f.design_lines.1;
        let (printing, others): (Vec<_>, Vec<_>) = f
            .moves
            .iter()
            .partition(|one| design.contains(&one.line) && one.filament > Some(0.0));
        assert_eq!(printing.len(), 4, "{flavor}");
        for one in printing {
            let turn = one.turn.as_ref().expect("a printing move is an arc");
            assert!(!turn.clockwise, "{flavor}");
            for n in 0..2 {
                // The start and the way to the centre are each a written number.
                let centre = one.start[n].unwrap() + turn.to_centre[n].unwrap();
                assert!((centre - 100.0).abs() <= 2.0 * ROUNDING, "{flavor}");
            }
        }
        assert!(others.iter().all(|one| one.turn.is_none()), "{flavor}");

        let square = complete_file(&ir("square"), &warm(flavor)).unwrap();
        assert!(square.moves.iter().all(|one| one.turn.is_none()));
    }
}

#[test]
fn an_arc_of_the_start_says_what_is_known_of_it() {
    let turn = |plane, arc| {
        let start = ["T0", "G28", "G90", "G1 X10 Y10 Z5 F3000", plane, arc, "G17"];
        let f = complete_file(&ir("square"), &heated_start(profile("duet"), &start)).unwrap();
        let mut turns = f.moves.into_iter().filter_map(|one| one.turn);
        let turn = turns.next().expect("the start has an arc");
        assert_eq!(turns.next(), None);
        (turn.clockwise, turn.to_centre)
    };
    let known = [Some(2.0), Some(-1.0)];
    assert_eq!(turn("G17", "G2 X14 Y8 I2 J-1"), (true, known));
    assert_eq!(turn("G17", "G3 X14 Y8 I2 J-1"), (false, known));
    // The centre of an arc in another plane is not one in XY.
    assert_eq!(turn("G18", "G2 X14 Z5 I2 K0"), (true, [None; 2]));
}

#[test]
fn the_extents_of_an_arc_are_those_of_its_curve() {
    let facts = |end, clockwise| {
        let tp = design_ir(&[extruder_on(), to(10.0, 0.0), arc(end, clockwise)]);
        let facts = complete_file(&tp, &warm("marlin")).unwrap().facts;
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
    let p = warm("marlin");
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
    let (_, what) = refusal(complete_file(&tp, &warm("duet")));
    assert!(what.contains("plane XY"), "{what}");
    // Only some builds of Marlin have G18, so nobody knows the plane.
    refusal(complete_file(&tp, &warm("marlin")));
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
    let f = complete_file(&tp, &warm("marlin")).unwrap();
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
    let (_, what) = refusal(complete_file(&tp, &warm("marlin")));
    assert!(what.contains("X at the start of the arc"), "{what}");
}

#[test]
fn a_dwell_and_a_comment_are_no_moves() {
    let mut tp = ir("square");
    tp.segments.insert(2, manual("; half way"));
    let dwell = design_ir(&[Op::Dwell { seconds: 1.0 }]).segments.remove(0);
    assert_eq!(dwell.kind, SegmentKind::Dwell);
    tp.segments.insert(3, dwell);
    let f = complete_file(&tp, &warm("marlin")).unwrap();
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
    let facts = complete_file(&tp, &warm("marlin")).unwrap().facts;
    assert!((facts.filament - filament(&tp)).abs() < 2.0 * ROUNDING);
    assert!(facts.filament > 2.0);
    assert_eq!(facts.printed_length, 10.0);
    let in_place = design_ir(&[to(0.0, 0.0), more]);
    assert!(matches!(
        complete_file(&in_place, &warm("marlin")),
        Err(CompleteError::Empty)
    ));
}

#[test]
fn a_number_half_way_between_two_written_ones_is_no_difference() {
    // 9.1234565 is written with one decimal less; between binary numbers the difference may be a hair above the half.
    for n in 0..700 {
        let x = 8.0 + f64::from(n) * 0.01 + 0.0000005;
        let tp = design_ir(&[extruder_on(), to(0.0, 0.0), to(x, 0.0)]);
        complete_file(&tp, &warm("marlin")).unwrap();
    }
}

#[test]
fn a_design_line_that_is_missing_is_caught() {
    let (tp, p) = (ir("square"), warm("marlin"));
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
        let mut p = warm(flavor);
        let good = complete_file(&ir("square"), &p).unwrap();
        p.end_gcode = Some(GcodeProcedure::Lines(vec![bad.into(), "M104 S0".into()]));
        let (line, word) = refused(complete_file(&ir("square"), &p));
        // Behind the comment that ends the design and `G92 E0`.
        assert_eq!(line, good.design_lines.1 + 3, "{flavor} {bad}");
        assert_eq!(word, why, "{flavor} {bad}");
        // Also if nothing stands behind it.
        p.end_gcode = Some(GcodeProcedure::Lines(vec!["M104 S0".into(), bad.into()]));
        refused(complete_file(&ir("square"), &p));
        let p = heated_start(profile(flavor), &["T0", "G28", bad]);
        assert_eq!(refused(complete_file(&ir("square"), &p)), (3, why.into()));
        let tp = with_manual_gcode_first(ir("square"), bad);
        let (line, _) = refused(complete_file(&tp, &warm(flavor)));
        assert_eq!(line, good.design_lines.0, "{flavor} {bad}");
    }
}

#[test]
fn a_command_may_end_the_print_only_as_the_last_one() {
    for (flavor, stop) in [("klipper", "M112"), ("marlin", "M112"), ("duet", "M0")] {
        let with_end = |lines: &[&str]| {
            let mut p = warm(flavor);
            let lines = lines.iter().map(|line| line.to_string()).collect();
            p.end_gcode = Some(GcodeProcedure::Lines(lines));
            complete_file(&ir("square"), &p)
        };
        let f = with_end(&["M104 S0", stop, "; the end", ""]).unwrap();
        let (line, word) = refused(with_end(&["M104 S0", stop, "; the end", "M140 S0"]));
        assert_eq!(line, f.design_lines.1 + 4, "{flavor}");
        assert!(word.contains("never run"), "{word}");
        let p = heated_start(profile(flavor), &["G28", stop]);
        assert_eq!(refused(complete_file(&ir("square"), &p)).0, 2, "{flavor}");
    }
    // RepRapFirmware runs every command of a line.
    let with_end = |line: &str| {
        let mut p = warm("duet");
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
            let mut p = warm(flavor);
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
    let (_, what) = refusal(complete_file(&tp, &warm("duet")));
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
            let p = warm(flavor);
            let good = complete_file(&ir("square"), &p).unwrap();
            let (line, what) = refusal(complete_file(&tp, &p));
            assert!(what.contains(name), "{flavor} {left}: {what}");
            assert_eq!(line, good.design_lines.1 + 2, "{flavor} {left}");
        }
    }
    // The line from which it stays so, and not one that was taken back.
    let mut tp = ir("square");
    tp.segments.push(manual("G91\nG90\nG91"));
    let good = complete_file(&ir("square"), &warm("marlin")).unwrap();
    let (line, _) = refusal(complete_file(&tp, &warm("marlin")));
    assert_eq!(line, good.design_lines.1 + 3);
    // The rest is the design's to change, and so is what it takes back or only says again.
    for flavor in FIRMWARES {
        let mut tp = ir("square");
        tp.segments.push(manual(
            "G92 E0\nM104 S0\nM106 S0\nM140 S0\nG1 F600\nM220 S50\nM220 S100\nM221 S90\nM221 S100\nG90\nM83",
        ));
        complete_file(&tp, &warm(flavor)).unwrap();
    }
    // What the design found counts, and not what is usual: here the plane is XZ before and after it.
    let p = heated_start(profile("duet"), &["T0", "G28", "G18"]);
    complete_file(&ir("square"), &p).unwrap();
}

#[test]
fn another_speed_than_that_of_the_design_is_caught() {
    for flavor in FIRMWARES {
        let mut tp = ir("square");
        tp.segments.insert(2, manual("G1 F60"));
        let (_, what) = refusal(complete_file(&tp, &warm(flavor)));
        assert!(what.contains("feedrate"), "{flavor}: {what}");
        let p = heated_start(profile(flavor), &["T0", "G28", "M220 S50"]);
        if flavor != "klipper" {
            let (_, what) = refusal(complete_file(&ir("square"), &p));
            assert!(what.contains("feedrate"), "{flavor}: {what}");
        }
    }
    let p = heated_start(profile("klipper"), &["G28", "M220 S50"]);
    let (_, what) = refusal(complete_file(&ir("square"), &p));
    assert!(what.contains("feedrate"), "{what}");
}

#[test]
fn an_arc_is_a_whole_circle_in_the_file_only_if_it_is_one_in_the_design() {
    for flavor in FIRMWARES {
        let p = warm(flavor);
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
            let mut p = warm(flavor);
            p.start_gcode = nothing.clone();
            let read = complete_file(&ir("square"), &p);
            assert!(matches!(read, Err(CompleteError::NoStart)), "{read:?}");
            let mut p = warm(flavor);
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
    let p = heated_start(profile("marlin"), &["G28", "M600"]);
    let (_, what) = refusal(complete_file(&ir("square"), &p));
    assert!(!what.contains("macro") && !what.contains("T0"), "{what}");
}

#[test]
fn an_entry_with_a_line_break_becomes_its_lines() {
    let p = heated_start(profile("marlin"), &["; cold\nG28\r\nM82", "", "G92 E0"]);
    let f = complete_file(&ir("square"), &p).unwrap();
    let start = ["; cold", "G28", "M82", "", "G92 E0", "M109 S210", "G90"];
    assert_eq!(&f.lines[..7], start);
    assert!(f.lines.iter().all(|line| !line.contains(['\n', '\r'])));
    // Marlin ends a line here, and nothing that reads the file as text does.
    let p = heated_start(profile("marlin"), &["G28 ; \rM82"]);
    let (line, what) = refusal(complete_file(&ir("square"), &p));
    assert!(line == 1 && what.contains("carriage return"), "{what}");
}

#[test]
fn what_cannot_be_a_complete_file_is_refused() {
    let mut p = warm("marlin");
    p.start_gcode = None;
    assert!(matches!(
        complete_file(&ir("square"), &p),
        Err(CompleteError::NoStart)
    ));
    let mut p = warm("marlin");
    p.end_gcode = None;
    assert!(matches!(
        complete_file(&ir("square"), &p),
        Err(CompleteError::NoEnd)
    ));
    let mut p = warm("marlin");
    p.firmware.flavor = None;
    for p in [p, warm("grbl")] {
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
            complete_file(&tp, &warm("marlin")),
            Err(CompleteError::Empty)
        ));
    }
}

/// Why there is no file, where nothing is known to heat the nozzle.
fn cold<T>(result: Result<T, CompleteError>) -> String {
    match result {
        Err(refusal @ CompleteError::NoNozzleTemperature(_)) => refusal.to_string(),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("it was accepted"),
    }
}

/// The lines of the design that set the nozzle or the fan.
fn channels(f: &CompleteFile) -> Vec<&str> {
    let design = &f.lines[f.design_lines.0 - 1..f.design_lines.1];
    let set = |l: &&str| ["M104", "M109", "M106"].iter().any(|c| l.starts_with(c));
    design.iter().map(String::as_str).filter(set).collect()
}

#[test]
fn the_first_temperature_waits_and_a_later_one_does_not() {
    let f = complete_file(
        &design_ir(&[temp(220.0), line(), temp(205.0), line()]),
        &profile("marlin"),
    )
    .unwrap();
    let d = &f.lines[f.design_lines.0 - 1..f.design_lines.1];
    assert_eq!(
        d.iter()
            .filter(|l| l.starts_with("M10"))
            .collect::<Vec<_>>(),
        ["M109 S220", "M104 S205"]
    );
    assert!(d.iter().position(|l| l == "M109 S220") < d.iter().position(|l| l.starts_with("G1")));
}

#[test]
fn the_fan_is_written_when_it_changes() {
    let f = complete_file(
        &design_ir(&[temp(220.0), fan(0.0), line(), fan(1.0), line(), line()]),
        &profile("klipper"),
    )
    .unwrap();
    let fans: Vec<_> = f.lines.iter().filter(|l| l.starts_with("M106")).collect();
    assert_eq!(fans, ["M106 S0", "M106 S255"]);
}

#[test]
fn a_start_that_heats_is_not_repeated() {
    let p = with_start(profile("marlin"), &["G28", "M109 S220"]);
    let f = complete_file(&design_ir(&[temp(220.0), line()]), &p).unwrap();
    assert!(!f.lines[f.design_lines.0 - 1..f.design_lines.1]
        .iter()
        .any(|l| l.starts_with("M10")));
}

#[test]
fn nothing_that_heats_is_refused() {
    assert!(matches!(
        complete_file(&ir("square"), &profile("marlin")),
        Err(CompleteError::NoNozzleTemperature(_))
    ));
}

#[test]
fn a_macro_in_the_start_is_refused_with_its_reason() {
    let p = with_start(profile("klipper"), &["START_PRINT"]);
    let Err(CompleteError::ReadBack { what, .. }) =
        complete_file(&design_ir(&[temp(220.0), line()]), &p)
    else {
        panic!()
    };
    assert!(
        what.contains("START_PRINT") || what.contains("macro"),
        "{what}"
    );
}

#[test]
fn a_start_that_does_not_heat_leaves_the_design_to_heat() {
    let f = complete_file(
        &design_ir(&[temp(220.0), line()]),
        &with_start(profile("marlin"), &["G28"]),
    )
    .unwrap();
    assert!(f.lines.contains(&"M109 S220".to_string()) && f.lines.contains(&"M83".to_string()));
}

#[test]
fn what_is_in_effect_is_what_the_start_leaves() {
    let tp = in_effect(
        &ir("square"),
        &with_start(profile("marlin"), &["G28", "M109 S220"]),
    )
    .unwrap();
    assert!(tp.segments.iter().all(|s| s.temperature == Some(220.0)));
    let stated = in_effect(
        &design_ir(&[temp(205.0), line()]),
        &with_start(profile("marlin"), &["G28", "M109 S220"]),
    )
    .unwrap();
    assert!(stated
        .segments
        .iter()
        .filter(|s| !s.travel)
        .all(|s| s.temperature == Some(205.0)));
    assert!(matches!(
        in_effect(&ir("square"), &profile("marlin")),
        Err(CompleteError::NoNozzleTemperature(_))
    ));
}

#[test]
fn the_motion_is_what_emit_writes_without_the_temperature_and_the_fan() {
    let (cooler, hotter) = (manual("M104 S190"), manual("M106 S9\nG4 P5"));
    let mut tp = design_ir(&[
        fan(0.0),
        Op::Speed { print: 1200.0 },
        temp(215.0),
        line(),
        temp(210.0),
        line(),
        fan(0.5),
        quarter_arc_to_y(20.0),
        temp(205.0),
        fan(1.0),
        Op::Spline {
            points: vec![[Some(5.0), Some(25.0), None], [Some(9.0), Some(5.0), None]],
        },
        Op::Retract {
            distance: Some(0.8),
            speed: Some(1800.0),
        },
        temp(200.0),
        Op::Dwell { seconds: 1.0 },
        Op::Unretract {
            distance: Some(0.8),
            speed: Some(1800.0),
        },
        to(30.0, 30.0),
        fan(0.2),
        to(40.0, 30.0),
    ]);
    // Verbatim lines that change what the design states.
    let n = tp.segments.len();
    let of = tp.segments[n - 1].clone();
    for (at, mut one) in [(n - 1, hotter), (3, cooler)] {
        (one.temperature, one.fan) = (of.temperature, of.fan);
        tp.segments.insert(at, one);
    }
    // A blank verbatim line is a line too: first, last, alone in its run and beside others.
    let blank = || manual("\n");
    let mut nothing = blank();
    nothing.manual_gcode = Some(String::new());
    tp.segments.insert(0, blank());
    tp.segments.insert(4, blank());
    tp.segments.extend([
        manual("; a"),
        blank(),
        blank(),
        manual("; b"),
        nothing,
        blank(),
    ]);
    for flavor in FIRMWARES {
        let p = profile(flavor);
        let f = complete_file(&tp, &p).unwrap();
        let params = EmitParams {
            flavor: p.stated_flavor().unwrap(),
            ..EmitParams::default()
        };
        let mut wanted = emit_stream(tp.segments.iter().cloned().map(Ok), &params).unwrap();
        let mut design = f.lines[f.design_lines.0 - 1..f.design_lines.1].to_vec();
        let sets = |line: &String| ["M104", "M109", "M106"].iter().any(|c| line.starts_with(c));
        assert_eq!(
            wanted.iter().filter(|line| sets(line)).count(),
            2,
            "{flavor}"
        );
        wanted.retain(|line| !sets(line));
        design.retain(|line| !sets(line));
        assert_eq!(design, wanted, "{flavor}");
        assert!(wanted.len() > 30 && channels(&f).len() > 10, "{flavor}");
    }
}

/// From (20, 0) about the origin, counter-clockwise.
fn quarter_arc_to_y(y: f64) -> Op {
    arc([0.0, y], false)
}

#[test]
fn a_duet_start_heats_behind_its_tool() {
    let file = |start: &[&str], ops: &[Op]| {
        complete_file(&design_ir(ops), &with_start(profile("duet"), start))
    };
    let f = file(&["T0", "G28", "M109 S210"], &[line()]).unwrap();
    assert!(channels(&f).is_empty());
    // These set the target and do not wait.
    for heat in ["G10 P0 S210", "M568 P0 S210", "M104 S210"] {
        let f = file(&["T0", "G28", heat], &[line()]).unwrap();
        assert_eq!(channels(&f), ["M109 S210"], "{heat}");
    }
    for (start, left) in [
        (["M109 S210", "T0", "G28"], "`T0`"),
        (["T0", "G28", "G28"], "`T0`"),
        (["T0", "G28", "M568 P0 S210 A2"], "`M568 P0 S210 A2`"),
    ] {
        let why = cold(file(&start, &[line()]));
        assert!(why.contains(left) && why.contains("unknown"), "{why}");
        for way_out in ["in the design", "M109", "behind `T0`"] {
            assert!(why.contains(way_out), "{why}");
        }
        let f = file(&start, &[temp(210.0), line()]).unwrap();
        assert_eq!(channels(&f), ["M109 S210"]);
    }
}

#[test]
fn a_refusal_says_whether_the_target_is_zero_unset_or_lost() {
    let why = |flavor: &str, start: &[&str]| {
        cold(complete_file(
            &ir("square"),
            &with_start(profile(flavor), start),
        ))
    };
    for flavor in ["klipper", "marlin"] {
        assert!(why(flavor, &["G28"]).contains("no command"));
        assert!(why(flavor, &["G28", "M109 S210", "M104 S0"]).contains("is 0"));
        assert!(why(flavor, &["G28", "M109 S0"]).contains("is 0"));
    }
    let lost = why("marlin", &["M109 S210", "G28", "T1", "G28"]);
    assert!(lost.contains("line 3") && lost.contains("`T1`"), "{lost}");
    let lost = why("marlin", &["M109 I1", "G28"]);
    assert!(lost.contains("`M109 I1`"), "{lost}");
    // The design may turn it off itself before it prints, and a target that it states is no heat either if it is 0.
    let off = with_manual_gcode_first(ir("square"), "M104 S0");
    assert!(cold(complete_file(&off, &warm("marlin"))).contains("is 0"));
    let zero = design_ir(&[temp(0.0), line()]);
    assert!(cold(complete_file(&zero, &warm("marlin"))).contains("is 0"));
}

#[test]
fn a_temperature_that_the_firmware_takes_otherwise_is_refused() {
    let tp = design_ir(&[temp(215.5), line()]);
    for flavor in ["klipper", "duet"] {
        let f = complete_file(&tp, &profile(flavor)).unwrap();
        assert_eq!(channels(&f), ["M109 S215.5"], "{flavor}");
    }
    for ops in [
        &[temp(215.5), line()][..],
        &[temp(210.0), line(), temp(215.5), line()],
    ] {
        let (_, what) = refusal(complete_file(&design_ir(ops), &profile("marlin")));
        assert!(
            what.contains("215.5") && what.contains("takes 215 "),
            "{what}"
        );
    }
}

#[test]
fn a_fan_that_the_firmware_takes_otherwise_is_refused() {
    for flavor in FIRMWARES {
        for (speed, word) in [
            (0.5, "M106 S128"),
            (2.0 / 255.0, "M106 S2"),
            (0.0, "M106 S0"),
        ] {
            let tp = design_ir(&[temp(210.0), fan(speed), line(), line()]);
            let f = complete_file(&tp, &profile(flavor)).unwrap();
            assert_eq!(channels(&f), ["M109 S210", word], "{flavor}");
        }
    }
    let least = design_ir(&[temp(210.0), fan(1.0 / 255.0), line()]);
    for flavor in ["klipper", "marlin"] {
        let f = complete_file(&least, &profile(flavor)).unwrap();
        assert_eq!(channels(&f), ["M109 S210", "M106 S1"], "{flavor}");
    }
    let (_, what) = refusal(complete_file(&least, &profile("duet")));
    assert!(what.contains("`S1`") && what.contains("full"), "{what}");
}

#[test]
fn a_temperature_or_a_fan_that_cannot_be_written_is_refused() {
    for flavor in FIRMWARES {
        for (t, f) in [
            (f64::NAN, 1.0),
            (f64::INFINITY, 1.0),
            (210.0, f64::NAN),
            (210.0, -0.5),
            (210.0, 1.01),
        ] {
            let mut tp = design_ir(&[line()]);
            for one in &mut tp.segments {
                (one.temperature, one.fan) = (Some(t), Some(f));
            }
            let read = complete_file(&tp, &warm(flavor));
            assert!(
                matches!(read, Err(CompleteError::Emit(_))),
                "{t} {f}: {read:?}"
            );
        }
    }
}

#[test]
fn what_cannot_be_written_is_named() {
    let why = |tp: &Toolpath, p: &Profile| complete_file(tp, p).unwrap_err().to_string();
    for flavor in FIRMWARES {
        let mut tp = design_ir(&[line()]);
        tp.segments[1].fan = Some(1.01);
        assert_eq!(
            why(&tp, &warm(flavor)),
            "the motion cannot be written: the fan is 1.01, and it goes from 0 to 1"
        );
    }
    // A target of the start, which only RepRapFirmware reads so, and which the design leaves as it is.
    let hot = starts_cold_with("duet", &["G28", "M109 S1E999"]);
    assert_eq!(
        why(&design_ir(&[line()]), &hot),
        "the motion cannot be written: error: cannot emit non-finite nozzle temperature value (inf)"
    );
}

#[test]
fn a_temperature_or_a_fan_at_another_move_is_caught() {
    let ops = [
        temp(220.0),
        fan(0.0),
        line(),
        temp(205.0),
        fan(1.0),
        line(),
        line(),
    ];
    let tp = design_ir(&ops);
    for flavor in FIRMWARES {
        let p = warm(flavor);
        let f = complete_file(&tp, &p).unwrap();
        assert_eq!(
            channels(&f),
            ["M109 S220", "M106 S0", "M104 S205", "M106 S255"]
        );
        for (line, name) in [
            ("M109 S220", "nozzle"),
            ("M104 S205", "nozzle"),
            ("M106 S0", "fan"),
            ("M106 S255", "fan"),
        ] {
            let at = f.lines.iter().position(|l| l == line).unwrap();
            let wrong = |change: &dyn Fn(&mut Vec<String>)| {
                let mut lines = f.lines.clone();
                change(&mut lines);
                let read = read_back(&lines, p.stated_flavor().unwrap(), &tp, f.design_lines);
                let (_, what) = refusal(read);
                assert!(what.contains(name), "{flavor} {line}: {what}");
            };
            wrong(&|lines| lines[at].clear());
            wrong(&|lines| lines[at] = format!("{}1", &line[..line.len() - 1]));
            // Behind the next move.
            let next = (at..).find(|n| f.lines[*n].starts_with("G1")).unwrap();
            wrong(&|lines| lines[at..=next].rotate_left(1));
        }
    }
}

#[test]
fn what_a_verbatim_line_set_is_set_back_before_the_next_segment() {
    for flavor in FIRMWARES {
        let mut tp = design_ir(&[temp(210.0), fan(1.0), line(), line()]);
        let mut verbatim = manual("M104 S150\nM106 S0");
        (verbatim.temperature, verbatim.fan) = (Some(210.0), Some(1.0));
        tp.segments.insert(2, verbatim);
        let f = complete_file(&tp, &profile(flavor)).unwrap();
        let set = [
            "M109 S210",
            "M106 S255",
            "M104 S150",
            "M106 S0",
            "M104 S210",
            "M106 S255",
        ];
        assert_eq!(channels(&f), set, "{flavor}");
        // A design that states neither is left alone, but for the wait.
        tp = with_manual_gcode_first(ir("square"), "M104 S200\nM106 S9");
        let f = complete_file(&tp, &warm(flavor)).unwrap();
        assert_eq!(
            channels(&f),
            ["M104 S200", "M106 S9", "M109 S200"],
            "{flavor}"
        );
    }
}

#[test]
fn a_temperature_waits_until_the_design_has_printed() {
    let ops = [temp(215.0), to(0.0, 0.0), temp(200.0), line()];
    // The start heats to 210, and the design changes that twice before it prints.
    let f = complete_file(&design_ir(&ops), &warm("klipper")).unwrap();
    assert_eq!(channels(&f), ["M109 S215", "M109 S200"]);
    let f = complete_file(&design_ir(&[line(), temp(205.0), line()]), &warm("klipper")).unwrap();
    assert_eq!(channels(&f), ["M104 S205"]);
}

#[test]
fn the_advice_for_what_stays_unknown_is_not_to_take_it_back() {
    for (flavor, left) in [
        ("marlin", "G17"),
        ("marlin", "G11"),
        ("klipper", "M900 K0.05"),
        ("klipper", "G29"),
        ("klipper", "G91"),
        ("marlin", "M220 S50"),
    ] {
        let mut tp = ir("square");
        tp.segments.push(manual(left));
        let (_, what) = refusal(complete_file(&tp, &warm(flavor)));
        let known = what.contains("is another one");
        assert_eq!(known, ["G91", "M220 S50"].contains(&left), "{left}: {what}");
        assert_eq!(what.contains("Take it back"), known, "{left}: {what}");
        assert_eq!(
            what.contains("move it out of the design"),
            !known,
            "{left}: {what}"
        );
    }
}

#[test]
fn what_is_in_effect_needs_a_start_that_is_known_to_heat() {
    let p = with_start(profile("marlin"), &["M109 S210", "M109 I1", "G28"]);
    let why = cold(in_effect(&ir("square"), &p));
    assert!(why.contains("line 2") && why.contains("`M109 I1`"), "{why}");
    let stated = design_ir(&[temp(205.0), line()]);
    assert_eq!(in_effect(&stated, &p).unwrap(), stated);
    // A travel before it has none.
    let travel = design_ir(&[to(0.0, 0.0), temp(205.0), line()]);
    let read = in_effect(&travel, &p).unwrap();
    assert_eq!(read.segments[0].temperature, None);
    let p = with_start(profile("duet"), &["T0", "G28", "G10 P0 S210"]);
    let read = in_effect(&travel, &p).unwrap();
    assert_eq!(read.segments[0].temperature, Some(210.0));
    let mut p = profile("marlin");
    p.start_gcode = None;
    assert_eq!(in_effect(&travel, &p), Err(CompleteError::NoStart));
    let read = in_effect(&travel, &profile("grbl"));
    assert!(matches!(read, Err(CompleteError::Firmware(_))));
}

#[test]
fn a_fan_that_already_turns_so_is_not_repeated() {
    let ops = [temp(210.0), fan(0.5), line(), temp(205.0), line()];
    for flavor in FIRMWARES {
        let f = complete_file(&design_ir(&ops), &warm(flavor)).unwrap();
        assert_eq!(channels(&f), ["M106 S128", "M104 S205"], "{flavor}");
        let p = heated_start(profile(flavor), &["T0", "G28", "M106 S128"]);
        if flavor != "klipper" {
            let f = complete_file(&design_ir(&ops), &p).unwrap();
            assert_eq!(channels(&f), ["M104 S205"], "{flavor}");
        }
    }
}

fn unretract() -> Op {
    Op::Unretract {
        distance: Some(2.0),
        speed: Some(1800.0),
    }
}

fn retract() -> Op {
    Op::Retract {
        distance: Some(0.8),
        speed: Some(1800.0),
    }
}

#[test]
fn filament_does_not_move_before_something_heats() {
    for flavor in FIRMWARES {
        let start = ["T0", "G28"];
        let cold_start = match flavor {
            "duet" => with_start(profile(flavor), &start),
            _ => with_start(profile(flavor), &start[1..]),
        };
        for moves_filament in [unretract(), retract()] {
            let place = Op::Move {
                x: Some(0.0),
                y: Some(0.0),
                z: Some(5.0),
            };
            let late = [place.clone(), moves_filament.clone(), temp(220.0), line()];
            let tp = design_ir(&late);
            let why = cold(complete_file(&tp, &cold_start));
            let says = if flavor == "duet" {
                "`T0`"
            } else {
                "no command"
            };
            assert!(why.contains(says) && why.contains("filament"), "{why}");
            assert_eq!(cold(in_effect(&tp, &cold_start)), why);
            // A start that heats is enough.
            let f = complete_file(&tp, &warm(flavor)).unwrap();
            assert_eq!(channels(&f), ["M109 S220"], "{flavor}");

            let first = [temp(220.0), place, moves_filament, line()];
            let f = complete_file(&design_ir(&first), &cold_start).unwrap();
            assert_eq!(channels(&f), ["M109 S220"], "{flavor}");
            let at = |is: &dyn Fn(&&String) -> bool| f.lines.iter().position(|l| is(&l)).unwrap();
            let heat = at(&|l| *l == "M109 S220");
            assert!(heat < at(&|l| l.starts_with("G1") && l.contains(" E")));
        }
    }
}

#[test]
fn a_temperature_still_waits_behind_a_prime() {
    let ops = [temp(220.0), to(0.0, 0.0), unretract(), temp(205.0), line()];
    let f = complete_file(&design_ir(&ops), &profile("marlin")).unwrap();
    assert_eq!(channels(&f), ["M109 S220", "M109 S205"]);
}

#[test]
fn what_a_verbatim_line_heats_is_in_effect() {
    let temperatures = |tp: &Toolpath, p: &Profile| -> Vec<_> {
        let read = in_effect(tp, p).unwrap();
        read.segments.iter().map(|s| s.temperature).collect()
    };
    for flavor in FIRMWARES {
        let p = match flavor {
            "duet" => with_start(profile(flavor), &["T0", "G28"]),
            _ => profile(flavor),
        };
        // The verbatim segment itself finds what was there before it.
        let mut tp = with_manual_gcode_first(ir("square"), "M104 S220");
        let mut wanted = vec![Some(220.0); 6];
        wanted[0] = None;
        assert_eq!(temperatures(&tp, &p), wanted, "{flavor}");

        tp.segments.insert(4, manual("M104 S200"));
        wanted.insert(5, Some(200.0));
        wanted[6] = Some(200.0);
        assert_eq!(temperatures(&tp, &p), wanted, "{flavor}");

        // What a segment states stays, and is what an unset one behind it gets.
        tp.segments[5].temperature = Some(190.0);
        wanted[5] = Some(190.0);
        wanted[6] = Some(190.0);
        assert_eq!(temperatures(&tp, &p), wanted, "{flavor}");
    }
}

#[test]
fn what_is_in_effect_has_no_other_answer_than_the_file() {
    let mut no_end = warm("marlin");
    no_end.end_gcode = None;
    let travel = design_ir(&[to(0.0, 0.0), to(10.0, 0.0)]);
    let moved = with_manual_gcode_first(ir("square"), "G91");
    for (tp, p) in [
        (ir("square"), profile("marlin")),
        (ir("square"), profile("grbl")),
        (ir("square"), no_end),
        (travel, warm("marlin")),
        (moved, warm("klipper")),
        (
            ir("square"),
            with_start(profile("klipper"), &["START_PRINT"]),
        ),
        (
            ir("square"),
            with_start(profile("klipper"), &["G28", "G1 X"]),
        ),
        (design_ir(&[temp(215.5), line()]), profile("marlin")),
    ] {
        let refusal = complete_file(&tp, &p).unwrap_err();
        assert_eq!(in_effect(&tp, &p), Err(refusal));
    }
}

/// From the place where the head is, to a stated one.
fn there(x: f64) -> Op {
    Op::Move {
        x: Some(x),
        y: Some(50.0),
        z: Some(0.2),
    }
}

fn verbatim(text: &str) -> Op {
    Op::ManualGcode {
        text: text.to_string(),
    }
}

/// Both answers for a design, which have to be one.
fn cold_ops(ops: &[Op], p: &Profile) -> String {
    let tp = design_ir(ops);
    let why = cold(complete_file(&tp, p));
    assert_eq!(cold(in_effect(&tp, p)), why);
    why
}

#[test]
fn filament_is_not_pushed_through_a_nozzle_that_went_cold() {
    for flavor in FIRMWARES {
        let p = warm(flavor);
        let off = || [verbatim("M104 S0"), temp(0.0)];
        // A heated prime or retraction, and a cold print. The line that turned it off is named.
        let [by_hand, stated] = off();
        for (ops, line) in [
            (
                vec![
                    temp(215.0),
                    there(0.0),
                    retract(),
                    by_hand,
                    stated,
                    unretract(),
                    line(),
                ],
                "`M104 S0`",
            ),
            (
                vec![temp(215.0), there(0.0), unretract(), temp(0.0), line()],
                "`M109 S0`",
            ),
            // It has printed, and prints on.
            (vec![temp(215.0), line(), temp(0.0), line()], "`M104 S0`"),
            (vec![line(), verbatim("M104 S0"), line()], "`M104 S0`"),
            // Or primes.
            (
                vec![temp(215.0), line(), temp(0.0), retract(), unretract()],
                "`M104 S0`",
            ),
        ] {
            let why = cold_ops(&ops, &p);
            assert!(
                why.contains("is 0") && why.contains(line),
                "{flavor}: {why}"
            );
        }
    }
    // A target that was lost on the way.
    for (flavor, lost) in [("duet", "M568 P0 A1"), ("marlin", "M104 I1")] {
        for before in [unretract(), retract(), to(9.0, 9.0)] {
            let ops = [
                temp(215.0),
                there(0.0),
                extruder_on(),
                before,
                // It states none after this.
                verbatim(lost),
            ];
            let mut tp = design_ir(&ops);
            tp.segments.append(&mut design_ir(&[line()]).segments);
            let why = cold(complete_file(&tp, &warm(flavor)));
            assert!(why.contains(lost) && why.contains("unknown"), "{why}");
            assert_eq!(cold(in_effect(&tp, &warm(flavor))), why);
        }
    }
}

#[test]
fn a_print_may_end_with_a_retraction_from_a_nozzle_turned_off() {
    for flavor in FIRMWARES {
        for off in [temp(0.0), verbatim("M104 S0")] {
            let mut tp = design_ir(&[line(), off, retract()]);
            let last = tp.segments.len() - 1;
            assert!(tp.segments[last].filament.value() < 0.0);
            let f = complete_file(&tp, &warm(flavor)).unwrap();
            assert_eq!(channels(&f), ["M104 S0"], "{flavor}");
            let read = in_effect(&tp, &warm(flavor)).unwrap();
            assert_eq!(read.segments[last].temperature, Some(0.0), "{flavor}");
            // Nor does it matter for a retraction that nobody knows the target any more.
            if flavor == "duet" {
                tp.segments.insert(last, manual("M568 P0 A1"));
                tp.segments[last + 1].temperature = None;
                complete_file(&tp, &warm(flavor)).unwrap();
            }
        }
    }
}

/// The axes that no command homed, and what the refusal says.
fn not_homed<T>(result: Result<T, CompleteError>) -> (Vec<&'static str>, String) {
    match result {
        Err(CompleteError::NotHomed(axes)) => {
            let refusal = CompleteError::NotHomed(axes.clone());
            (axes, refusal.to_string())
        }
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("it was accepted"),
    }
}

/// On RepRapFirmware behind `T0`, without which nothing is pushed.
fn starts_with(flavor: &str, lines: &[&str]) -> Profile {
    let tool = ["T0"].iter().filter(|_| flavor == "duet");
    let lines: Vec<_> = tool.chain(lines).copied().collect();
    heated_start(profile(flavor), &lines)
}

fn ends_with(mut profile: Profile, lines: &[&str]) -> Profile {
    let lines = lines.iter().map(|line| line.to_string()).collect();
    profile.end_gcode = Some(GcodeProcedure::Lines(lines));
    profile
}

#[test]
fn a_start_that_does_not_home_every_axis_is_refused() {
    for flavor in ["klipper", "marlin"] {
        for (start, left, named) in [
            (&["G90"][..], &["X", "Y", "Z"][..], "homes X, Y and Z "),
            (&["G28 X Y"], &["Z"], "homes Z "),
            (&["G28 Z"], &["X", "Y"], "homes X and Y "),
            (&["; G28"], &["X", "Y", "Z"], "homes X, Y and Z "),
        ] {
            let p = heated_start(profile(flavor), start);
            let (axes, why) = not_homed(complete_file(&ir("square"), &p));
            assert_eq!(axes, left, "{flavor} {start:?}");
            assert!(why.contains(named), "{flavor} {start:?}: {why}");
            assert!(why.contains("`G28` in the start"), "{flavor}: {why}");
            assert_eq!(not_homed(in_effect(&ir("square"), &p)).0, left);
        }
        // The design may home itself, before its first move.
        let p = heated_start(profile(flavor), &["G28 X"]);
        let tp = with_manual_gcode_first(ir("square"), "; home it\nG28 Y\nG28 Z");
        complete_file(&tp, &p).unwrap();
        let mut late = design_ir(&[to(0.0, 0.0), extruder_on(), to(10.0, 0.0)]);
        late.segments.insert(1, manual("G28"));
        assert_eq!(not_homed(complete_file(&late, &p)).0, ["Y", "Z"]);
    }
    for flavor in FIRMWARES {
        for start in [&["G28"][..], &["G28 X", "G28 Y Z"], &["G28 Z", "G28"]] {
            complete_file(&ir("square"), &starts_with(flavor, start)).unwrap();
        }
    }
    // Behind `T0` only homing makes the offsets of RepRapFirmware known, so there the move itself is refused.
    for (start, axis) in [(["G90", "G21"], "X at"), (["G28 X", "G28 Y"], "Z at")] {
        let (_, what) = refusal(complete_file(&ir("square"), &starts_with("duet", &start)));
        assert!(what.starts_with(axis), "{what}");
    }
    // A travel needs no tool. Nobody can say whether a line below `if` runs.
    let travels = design_ir(&[to(0.0, 0.0), extruder_on(), to(10.0, 0.0)]);
    for start in [&["G90"][..], &["if true", "  G28", "G90"]] {
        let p = with_start(profile("duet"), start);
        let (axes, _) = not_homed(complete_file(&travels, &p));
        assert_eq!(axes, ["X", "Y", "Z"], "{start:?}");
    }
}

/// What is wrong, where the design states another tool than the active one.
fn wrong_tool(result: Result<CompleteFile, CompleteError>) -> String {
    let (_, what) = refusal(result);
    for words in ["F34", "no tool change", "start of the profile"] {
        assert!(what.contains(words), "{words}: {what}");
    }
    what
}

#[test]
fn a_tool_that_the_start_did_not_select_is_refused() {
    let tool = |index| Op::Tool { index };
    let selects = |flavor: &str, index: u32| match flavor {
        "klipper" if index == 0 => "ACTIVATE_EXTRUDER EXTRUDER=extruder".to_string(),
        "klipper" => format!("ACTIVATE_EXTRUDER EXTRUDER=extruder{index}"),
        _ => format!("T{index}"),
    };
    for flavor in FIRMWARES {
        let start = |index| heated_start(profile(flavor), &[&selects(flavor, index), "G28"]);
        for (active, other) in [(0, 1), (1, 0)] {
            let p = start(active);
            let stated = design_ir(&[tool(active), line(), line()]);
            let f = complete_file(&stated, &p).unwrap();
            // The tool has no line of its own, so the file is that of a design without one.
            let silent = complete_file(&design_ir(&[line(), line()]), &p).unwrap();
            assert_eq!(f.lines, silent.lines, "{flavor}");

            // Before the first move, also if that is a travel, and after it.
            for ops in [
                vec![tool(other), line()],
                vec![tool(other), to(5.0, 5.0), line()],
                vec![tool(active), line(), tool(other), line()],
                vec![line(), tool(other), retract()],
            ] {
                let what = wrong_tool(complete_file(&design_ir(&ops), &p));
                let both = [format!("tool {other}"), format!("tool {active}")];
                assert!(both.iter().all(|t| what.contains(t)), "{flavor}: {what}");
            }
        }
    }
    // Of a travel nothing else is unknown before a tool is selected.
    let ops = [tool(0), to(5.0, 5.0), line()];
    let p = with_start(profile("duet"), &["G28"]);
    let what = wrong_tool(complete_file(&design_ir(&ops), &p));
    assert!(
        what.contains("tool 0") && what.contains("not known"),
        "{what}"
    );
    let p = with_start(profile("duet"), &["T-1", "G28"]);
    let what = wrong_tool(complete_file(&design_ir(&ops), &p));
    assert!(
        what.contains("tool 0") && what.contains("no tool is active"),
        "{what}"
    );
}

#[test]
fn a_design_may_change_the_extruder_of_klipper_itself() {
    let change = "ACTIVATE_EXTRUDER EXTRUDER=extruder1";
    let second = |states: &[Op]| {
        let mut ops = vec![temp(220.0), line(), line(), verbatim(change)];
        ops.extend(states.iter().cloned());
        ops.push(line());
        design_ir(&ops)
    };
    let p = warm("klipper");
    let tp = second(&[Op::Tool { index: 1 }]);
    let f = complete_file(&tp, &p).unwrap();
    // The new extruder has a target of its own, which nothing has set.
    let at = f.lines.iter().position(|l| l == change).unwrap();
    assert_eq!(f.lines[at + 1], "M104 S220");
    assert_eq!(channels(&f), ["M109 S220", "M104 S220"]);
    assert!((f.facts.filament - filament(&tp)).abs() < 4.0 * ROUNDING);
    assert!((f.facts.printed_length - 30.0).abs() < 1e-9);
    // The end turns off the active one only.
    assert_eq!(f.warnings.len(), 1, "{:?}", f.warnings);
    assert!(f.warnings[0].contains("tool 0") && f.warnings[0].contains("`M104 T0 S0`"));

    wrong_tool(complete_file(&second(&[Op::Tool { index: 0 }]), &p));
    let mut unheated = second(&[]);
    unheated.segments.last_mut().unwrap().temperature = None;
    assert!(cold(complete_file(&unheated, &p)).contains(change));
}

#[test]
fn a_tilted_segment_is_refused() {
    let orient = |i, j, k| Op::Orient { i, j, k };
    for flavor in FIRMWARES {
        let p = warm(flavor);
        let upright = design_ir(&[orient(0.0, 0.0, 1.0), line(), line()]);
        let f = complete_file(&upright, &p).unwrap();
        let silent = complete_file(&design_ir(&[line(), line()]), &p).unwrap();
        assert_eq!(f.lines, silent.lines, "{flavor}");
        for tilt in [
            orient(0.1, 0.0, 0.99),
            orient(0.0, 0.0, -1.0),
            orient(0.0, 1e-9, 1.0),
        ] {
            for ops in [
                vec![tilt.clone(), line()],
                vec![line(), tilt.clone(), line()],
                // Nothing moves while it is tilted.
                vec![line(), tilt, Op::Dwell { seconds: 1.0 }],
            ] {
                let tp = design_ir(&ops);
                let refusal = complete_file(&tp, &p).unwrap_err();
                let why = refusal.to_string();
                assert!(matches!(refusal, CompleteError::Emit(_)), "{why}");
                assert!(why.contains("three axes"), "{why}");
                assert_eq!(in_effect(&tp, &p), Err(refusal), "{flavor}");
            }
        }
    }
}

/// What the moves behind the design move of the filament, in mm.
fn moved_by_the_end(f: &CompleteFile) -> f64 {
    let end = f.moves.iter().filter(|one| one.line > f.design_lines.1);
    end.map(|one| one.filament.expect("it is known")).sum()
}

#[test]
fn the_end_runs_in_the_mode_of_e_that_the_profile_means() {
    let end = ["G92 E10", "G1 E7 F1800", "M104 S0", "M140 S0"];
    let goes_back = ["M82", "G92 E0"];
    let stays = ["G92 E0"];
    for flavor in FIRMWARES {
        for (start, added, filament) in [
            (&["G28", "M82"][..], &goes_back[..], -3.0),
            (&["G28"], &goes_back, -3.0),
            (&["G28", "M83"], &stays, 7.0),
            // The last one counts.
            (&["G28", "M83", "M82"], &goes_back, -3.0),
            (&["G28", "M82", "M83"], &stays, 7.0),
        ] {
            let p = ends_with(starts_with(flavor, start), &end);
            let f = complete_file(&ir("square"), &p).unwrap();
            let behind: Vec<_> = added.iter().chain(&end).copied().collect();
            assert_eq!(f.lines[f.design_lines.1], "; end of design motion");
            let read = &f.lines[f.design_lines.1 + 1..];
            assert_eq!(read, behind, "{flavor} {start:?}");
            assert!(
                (moved_by_the_end(&f) - filament).abs() < 1e-9,
                "{flavor} {start:?}"
            );
        }
        // An end that says nothing pulls what it says, and not all that was printed.
        for start in [&["G28", "M82"][..], &["G28"], &["G28", "M83"]] {
            let p = ends_with(starts_with(flavor, start), &["G1 E-1 F1800", "M104 S0"]);
            let f = complete_file(&ir("square"), &p).unwrap();
            assert!(
                (moved_by_the_end(&f) + 1.0).abs() < 1e-9,
                "{flavor} {start:?}"
            );
        }
    }
    // On Klipper `E` is relative after `G91` too.
    let p = ends_with(starts_with("klipper", &["G28", "M82", "G91"]), &end);
    let f = complete_file(&ir("square"), &p).unwrap();
    assert_eq!(f.lines[f.design_lines.1 + 1..][..2], [stays[0], end[0]]);
}

#[test]
fn an_arc_warns_where_the_firmware_may_not_run_it() {
    let design: Design = serde_json::from_str(&read("conformance/stage1/arc.json")).unwrap();
    let circle = resolve_checked(&design, &ResolveParams::default()).unwrap();
    for (flavor, needs) in [
        ("klipper", &["`[gcode_arcs]`", "`printer.cfg`"][..]),
        ("marlin", &["`ARC_SUPPORT`"]),
        ("duet", &[]),
    ] {
        let warnings = |tp: &Toolpath, p: &Profile| complete_file(tp, p).unwrap().warnings;
        let said = warnings(&circle, &warm(flavor));
        assert_eq!(said.is_empty(), needs.is_empty(), "{flavor}: {said:?}");
        if let [said] = &said[..] {
            // How many, and what becomes of them.
            for words in needs.iter().chain(&["4", "missing", "starts elsewhere"]) {
                assert!(said.contains(words), "{words}: {said}");
            }
        }
        assert!(said.len() < 2, "{said:?}");
        assert!(warnings(&ir("square"), &warm(flavor)).is_empty());
        // An arc of the start is none of the design.
        let start = ["G28", "G90", "G1 X10 Y10 Z5 F3000", "G2 X14 Y8 I2 J-1"];
        let p = starts_with(flavor, &start);
        assert!(warnings(&ir("square"), &p).is_empty(), "{flavor}");
    }
}

#[test]
fn a_heater_that_stays_on_is_named_with_what_turns_it_off() {
    for flavor in FIRMWARES {
        let p = starts_with(flavor, &["G28", "M140 S60"]);
        let warnings = |tp: &Toolpath, end: &[&str]| {
            let p = ends_with(p.clone(), end);
            complete_file(tp, &p).unwrap().warnings
        };
        let square = ir("square");
        let said = warnings(&square, &["M84"]);
        assert_eq!(said.len(), 2, "{flavor}: {said:?}");
        for (said, words) in said.iter().zip([
            ["nozzle", "210 °C", "`M104 S0`"],
            ["bed", "60 °C", "`M140 S0`"],
        ]) {
            assert!(words.iter().all(|w| said.contains(w)), "{flavor}: {said}");
        }
        // What each names is what silences it.
        assert_eq!(warnings(&square, &["M84", "M104 S0"]), said[1..]);
        assert_eq!(warnings(&square, &["M140 S0", "M84"]), said[..1]);
        assert!(warnings(&square, &["M104 S0", "M140 S0", "M84"]).is_empty());
        // So does a design that turns the nozzle off itself.
        let mut off = square.clone();
        off.segments.push(manual("M104 S0"));
        assert_eq!(warnings(&off, &["M84"]), said[1..]);
        // The target at the end counts, and not that of the start.
        let cooler = design_ir(&[temp(200.0), line()]);
        assert!(warnings(&cooler, &["M140 S0"])[0].contains("200 °C"));
    }
    // A target that nobody knows gives no warning.
    for (flavor, end) in [("klipper", "END_PRINT"), ("marlin", "M104 I1\nM140 I1")] {
        let p = ends_with(starts_with(flavor, &["G28", "M140 S60"]), &[end]);
        let f = complete_file(&ir("square"), &p).unwrap();
        assert!(f.warnings.is_empty(), "{flavor}: {:?}", f.warnings);
    }
    // In the order of the file: the arcs stand before its last line.
    let p = ends_with(starts_with("klipper", &["G28", "M140 S60"]), &["M84"]);
    let tp = design_ir(&[extruder_on(), to(10.0, 0.0), quarter_arc()]);
    let said = complete_file(&tp, &p).unwrap().warnings;
    let about = ["gcode_arcs", "nozzle", "bed"];
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(said.iter().zip(about).all(|(s, a)| s.contains(a)));
}

#[test]
fn an_end_that_makes_e_absolute_itself_never_pulls_back_the_print() {
    let tp = design_ir(&[line(), line(), line(), line(), line(), line()]);
    let file = |flavor, end: &[&str]| {
        let p = ends_with(starts_with(flavor, &["G28", "M83"]), end);
        let f = complete_file(&tp, &p).unwrap();
        assert!(f.facts.filament > 2.9, "it prints more than the end pulls");
        f
    };
    let pull = "G1 E-2 F1800";
    for flavor in FIRMWARES {
        for (end, moves) in [
            // On Marlin `G90` makes `E` absolute too.
            (&["G90", pull][..], -2.0),
            (&["M82", pull], -2.0),
            (&["G90", "M82", pull, "G1 E-1.5"], -1.5),
            // An end that stays relative moves what it moved, also if it says itself from where it counts.
            (&[pull, "G1 E0.5"], -1.5),
            (&["G92 E10", "G1 E7 F1800"], 7.0),
            (&["G91", pull], -2.0),
        ] {
            let moved = moved_by_the_end(&file(flavor, end));
            assert!((moved - moves).abs() < 1e-9, "{flavor} {end:?}: {moved}");
        }
    }
    for flavor in FIRMWARES {
        let f = file(flavor, &["G90", pull]);
        let behind = &f.lines[f.design_lines.1..];
        let wanted = ["; end of design motion", "G92 E0", "G90", pull];
        assert_eq!(behind, wanted, "{flavor}");
    }
}

/// On RepRapFirmware behind `T0`, and nothing heats the nozzle but these lines.
fn starts_cold_with(flavor: &str, lines: &[&str]) -> Profile {
    let tool = ["T0"].iter().filter(|_| flavor == "duet");
    let lines: Vec<_> = tool.chain(lines).copied().collect();
    with_start(profile(flavor), &lines)
}

#[test]
fn the_printer_waits_for_a_nozzle_that_the_start_only_sets() {
    let states = design_ir(&[temp(220.0), line(), line()]);
    let silent = design_ir(&[line(), line()]);
    for flavor in FIRMWARES {
        for (start, waits) in [
            (&["M104 S220", "G28"][..], &["M109 S220"][..]),
            (&["M104 S220", "G28", "M109 S220"], &[]),
            // The last target counts.
            (&["G28", "M109 S200", "M104 S220"], &["M109 S220"]),
            (&["G28", "M104 S200", "M109 S220"], &[]),
            // Another tool, or this one by its number.
            (&["G28", "M104 S220", "M109 T1 S220"], &["M109 S220"]),
            (&["G28", "M104 S220", "M109 T0 S220"], &[]),
            (&["G28", "M109 S220", "M104 T1 S150"], &[]),
            // A comment and a message are no command.
            (
                &["G28", "M104 S220 ; M109 S220", "M117 M109 S220"],
                &["M109 S220"],
            ),
        ] {
            let p = starts_cold_with(flavor, start);
            for tp in [&states, &silent] {
                let f = complete_file(tp, &p).unwrap();
                assert_eq!(channels(&f), waits, "{flavor} {start:?}");
                // Before the first segment, which is a travel.
                if let [waits] = waits {
                    assert_eq!(f.lines[f.design_lines.0 - 1], *waits, "{flavor}");
                }
            }
        }
    }
    // Other ways to wait do not count, and nobody can say whether a line below `if` runs.
    for (flavor, start, waits) in [
        (
            "klipper",
            &["TEMPERATURE_WAIT SENSOR=extruder MINIMUM=219"][..],
            &["M109 S220"][..],
        ),
        ("duet", &["M116"], &["M109 S220"]),
        ("duet", &["if true", "  M109 S220"], &["M109 S220"]),
        ("duet", &["if true", "  M84", "M109 S220"], &[]),
        // RepRapFirmware runs every command of a line.
        ("duet", &["G21 M109 S220"], &[]),
        ("duet", &["M109 S200 M104 S220"], &["M109 S220"]),
    ] {
        let start: Vec<_> = ["G28", "M104 S220"].iter().chain(start).copied().collect();
        for tp in [&states, &silent] {
            let f = complete_file(tp, &starts_cold_with(flavor, &start)).unwrap();
            assert_eq!(channels(&f), waits, "{flavor} {start:?}");
        }
    }
}

/// The target may be of the start only: to wait for it would bring the nozzle there before the design states a lower one.
#[test]
fn nothing_waits_before_segments_that_move_no_filament() {
    let heats = |text: &str| design_ir(&[verbatim(text), line()]);
    for flavor in FIRMWARES {
        let p = starts_cold_with(flavor, &["G28", "M104 S240"]);
        for (tp, waits) in [
            (
                design_ir(&[to(50.0, 0.0), temp(215.0), line()]),
                &["M109 S215"][..],
            ),
            (heats("M104 S215"), &["M104 S215", "M109 S215"]),
            (heats("M109 S215"), &["M109 S215"]),
        ] {
            let f = complete_file(&tp, &p).unwrap();
            assert_eq!(channels(&f), waits, "{flavor}");
        }
        // The fan parts the travel from the print, and the wait stands between them.
        let tp = design_ir(&[to(50.0, 0.0), fan(1.0), line()]);
        let f = complete_file(&tp, &p).unwrap();
        assert!(f.lines[f.design_lines.0 - 1].starts_with("G0 "));
        assert_eq!(channels(&f), ["M109 S240", "M106 S255"], "{flavor}");
        // A retraction moves filament too.
        let tp = design_ir(&[to(50.0, 0.0), retract(), fan(1.0), line()]);
        let f = complete_file(&tp, &p).unwrap();
        assert_eq!(f.lines[f.design_lines.0 - 1], "M109 S240", "{flavor}");
    }
}

/// Of the moves that Dry reads. A command that moves filament by itself, such as `M701`, may get a file. The wait for a target
/// of the start does not stand before a verbatim line, so its text has to hold its own `M109`.
#[test]
fn a_verbatim_move_that_the_design_does_not_have_gets_no_file() {
    let purge = "G1 X50 Y5 Z0.2 E10 F3000";
    for flavor in FIRMWARES {
        let p = starts_cold_with(flavor, &["G28", "M104 S220"]);
        for ops in [
            vec![verbatim(purge), line()],
            vec![verbatim(&format!("M109 S215\n{purge}")), line()],
            vec![to(0.0, 0.0), verbatim("G1 E10 F300"), line()],
            // It repeats the prime of the design.
            vec![to(0.0, 0.0), verbatim("G1 E2 F1800"), unretract(), line()],
            vec![line(), verbatim("G1 E2 F1800")],
        ] {
            let refusal = complete_file(&design_ir(&ops), &p).unwrap_err();
            let why = refusal.to_string();
            assert!(matches!(refusal, CompleteError::ReadBack { .. }), "{why}");
            assert!(why.contains("design"), "{flavor} {ops:?}: {why}");
        }
    }
}

#[test]
fn a_verbatim_target_is_waited_for_until_the_design_has_printed() {
    for flavor in FIRMWARES {
        let p = warm(flavor);
        let first = with_manual_gcode_first(ir("square"), "M104 S215");
        let f = complete_file(&first, &p).unwrap();
        assert_eq!(channels(&f), ["M104 S215", "M109 S215"], "{flavor}");
        // The design waits itself.
        let first = with_manual_gcode_first(ir("square"), "M104 S215\nM109 S215");
        let f = complete_file(&first, &p).unwrap();
        assert_eq!(channels(&f), ["M104 S215", "M109 S215"], "{flavor}");
        // A prime in place is no print, and it is hot before it.
        let primes = design_ir(&[to(0.0, 0.0), verbatim("M104 S215"), unretract(), line()]);
        let f = complete_file(&primes, &p).unwrap();
        assert_eq!(channels(&f), ["M104 S215", "M109 S215"], "{flavor}");
        // After the first print nothing waits.
        let later = design_ir(&[line(), verbatim("M104 S215"), line(), temp(200.0), line()]);
        let f = complete_file(&later, &p).unwrap();
        assert_eq!(channels(&f), ["M104 S215", "M104 S200"], "{flavor}");
    }
}

/// A purge in the start prints, and the design has not printed behind it: what it states or finds is still waited for.
#[test]
fn a_purge_in_the_start_is_not_the_print() {
    let purge = [
        "G28",
        "G90",
        "M83",
        "M109 S240",
        "G1 X0 Y0 Z0.3 F3000",
        "G1 X50 E5 F1200",
    ];
    for flavor in FIRMWARES {
        let p = starts_cold_with(flavor, &purge);
        let states = design_ir(&[temp(215.0), line(), temp(205.0), line()]);
        let f = complete_file(&states, &p).unwrap();
        let purged = |one: &FileMove| one.line < f.design_lines.0 && one.filament > Some(0.0);
        assert!(f.moves.iter().any(purged), "{flavor}");
        assert_eq!(channels(&f), ["M109 S215", "M104 S205"], "{flavor}");

        let p = starts_cold_with(flavor, &[&purge[..], &["M104 S220"]].concat());
        let f = complete_file(&design_ir(&[line()]), &p).unwrap();
        assert_eq!(channels(&f), ["M109 S220"], "{flavor}");
    }
}

/// The read-back skips a verbatim line, so nothing else would notice that its power was left out.
#[test]
fn a_power_on_a_verbatim_segment_is_refused_as_emit_refuses_it() {
    for flavor in FIRMWARES {
        let p = warm(flavor);
        let params = EmitParams {
            flavor: p.stated_flavor().unwrap(),
            ..EmitParams::default()
        };
        for power in [0.0, 600.0, -1.0, f64::NAN] {
            // Alone in its run, and behind a move.
            for at in [0, 3] {
                let mut tp = ir("square");
                let mut verbatim = manual("M117 a");
                verbatim.power = Some(power);
                tp.segments.insert(at, verbatim);
                let emitted = emit_stream(tp.segments.iter().cloned().map(Ok), &params);
                let why = emitted.unwrap_err().to_string();
                assert!(why.contains("power"), "{why}");
                let refusal = Err(CompleteError::Emit(why));
                assert_eq!(complete_file(&tp, &p), refusal, "{flavor} {power} {at}");
            }
        }
    }
}

#[test]
fn each_nozzle_of_klipper_is_waited_for_by_itself() {
    let [first, second] = ["", "1"].map(|n| format!("ACTIVATE_EXTRUDER EXTRUDER=extruder{n}"));
    for (start, waits) in [
        (
            &["M109 S220", "M104 T1 S210", &second][..],
            &["M109 S210"][..],
        ),
        (&["M109 S220", "M109 T1 S210", &second], &[]),
        (&["M109 S220", &second, "M109 S210"], &[]),
        (&["M109 S220", &second, "M109 S210", &first], &[]),
        (
            &["M109 S220", &second, "M104 T0 S200", &first],
            &["M109 S200"],
        ),
    ] {
        let start: Vec<_> = ["G28"].iter().chain(start).copied().collect();
        let p = with_start(profile("klipper"), &start);
        let f = complete_file(&ir("square"), &p).unwrap();
        assert_eq!(channels(&f), waits, "{start:?}");
    }
    // After the first print nothing waits, whichever nozzle it was.
    let p = with_start(profile("klipper"), &["G28", "M109 S220", "M104 T1 S210"]);
    let tp = design_ir(&[line(), verbatim(&second), line()]);
    assert!(channels(&complete_file(&tp, &p).unwrap()).is_empty());
}

#[test]
fn what_is_in_effect_is_the_target_that_the_wait_writes() {
    let p = starts_cold_with("klipper", &["G28", "M104 S220.1234567"]);
    let f = complete_file(&ir("square"), &p).unwrap();
    assert_eq!(channels(&f), ["M109 S220.123457"]);
    let read = in_effect(&ir("square"), &p).unwrap();
    let hot = |s: &Segment| s.temperature == Some(220.123457);
    assert!(read.segments.iter().all(hot));
    // A target that is written as 0 heats nothing, so nothing waits for it.
    let p = starts_cold_with("klipper", &["G28", "M104 S0.0000001"]);
    let f = complete_file(&ir("square"), &p).unwrap();
    assert!(channels(&f).is_empty());
}

#[test]
fn a_heater_that_stays_on_may_be_turned_off_by_reprapfirmware() {
    for flavor in FIRMWARES {
        let p = ends_with(starts_with(flavor, &["G28", "M140 S60"]), &["M84"]);
        let said = complete_file(&ir("square"), &p).unwrap().warnings;
        let more = match flavor {
            "duet" => ". This firmware runs `stop.g` after a job, or turns the heaters off if there is none",
            _ => "",
        };
        let wanted = [("the nozzle", 210, "M104"), ("the bed", 60, "M140")].map(|(what, celsius, off)| {
            format!(
                "after the last line of the file the target of {what} is still {celsius} °C. `{off} S0` in the end of \
                 the profile turns it off{more}"
            )
        });
        assert_eq!(said, wanted, "{flavor}");
    }
}

#[test]
fn an_orientation_that_does_not_fit_is_named_and_not_called_tilted() {
    for (k, says) in [(2.0, "(0, 0, 2)"), (-1.0, "(0, 0, -1)")] {
        let tp = design_ir(&[line(), Op::Orient { i: 0.0, j: 0.0, k }, line()]);
        let why = complete_file(&tp, &warm("marlin")).unwrap_err().to_string();
        for words in ["segment 2 ", says, "three axes", "only (0, 0, 1) fits"] {
            assert!(why.contains(words), "{words}: {why}");
        }
        assert!(!why.contains("tilt"), "{why}");
    }
}
