//! What `verify` does when a value a rule needs is unknown (#411): it reports the check as not made, once
//! for each rule and value, and judges nothing from the part that is known. One test for each rule, and for
//! each the control that it still judges what it can.
//!
//! Imported G-code is used where import produces the case; a hand-built segment where only other producers do.

use dry_core::verify::{KinematicContracts, RotaryContracts};
use dry_core::{
    apply_gated, emit_stream, import_gcode, resolve, verify, verify_stream, Contracts, Design,
    EmitParams, Feedrate, GcodeImportParams, Length, OptimizeMode, Report, ResolveParams, Segment,
    SegmentKind, Severity, Toolpath, Volume,
};

const ALL_MODES: [OptimizeMode; 3] = [
    OptimizeMode::Safe,
    OptimizeMode::Balanced,
    OptimizeMode::Max,
];

fn review(source: &str, c: &Contracts) -> Report {
    let params = GcodeImportParams {
        relative_e: true,
        line_width: Some(0.42),
        layer_height: Some(0.2),
        ..GcodeImportParams::default()
    };
    verify(&import_gcode(source, &params).expect("imports"), c)
}

fn check(segments: Vec<Segment>, c: &Contracts) -> Report {
    verify(&toolpath(segments), c)
}

fn toolpath(segments: Vec<Segment>) -> Toolpath {
    Toolpath {
        version: 0,
        meta: None,
        segments,
    }
}

type Point = [Option<f64>; 3];

/// A printing line with a declared length that agrees with the known axes, as import writes it.
fn line(start: Point, end: Point) -> Segment {
    let mm = |p: Point| p.map(|v| v.map(Length::mm));
    let square: f64 = (0..3)
        .filter_map(|k| Some((end[k]? - start[k]?).powi(2)))
        .sum();
    let length = square.sqrt();
    Segment {
        start: mm(start),
        end: mm(end),
        travel: false,
        speed: Feedrate(1200.0),
        length: Length::mm(length),
        volume: Volume(0.8),
        filament: Length::mm(0.33),
        width: Some(Length::mm(0.4)),
        height: Some(Length::mm(0.2)),
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: Some(210.0),
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    }
}

fn at(x: f64, y: f64, z: f64) -> Point {
    [Some(x), Some(y), Some(z)]
}

const NOWHERE: Point = [None; 3];

/// The findings of one rule, as (severity, segment, message).
fn of<'a>(r: &'a Report, rule: &str) -> Vec<(Severity, Option<usize>, &'a str)> {
    r.findings
        .iter()
        .filter(|f| f.rule == rule)
        .map(|f| (f.severity, f.segment, f.message.as_str()))
        .collect()
}

/// The `not-checked` findings about `rule`. Every one is a warning whose message starts with the rule.
fn unchecked(r: &Report, rule: &str) -> Vec<(usize, String)> {
    let head = format!("{rule} was not checked on ");
    of(r, "not-checked")
        .into_iter()
        .filter(|(_, _, message)| message.starts_with(&head))
        .map(|(severity, segment, message)| {
            assert_eq!(severity, Severity::Warning);
            (
                segment.expect("the first place"),
                message[head.len()..].into(),
            )
        })
        .collect()
}

fn once(segment: usize, value: &str) -> (usize, String) {
    (segment, format!("1 move: {value} is unknown"))
}

fn limits() -> Contracts {
    Contracts::default()
}

fn flow(max: f64) -> Contracts {
    Contracts {
        max_flow: Some(max),
        ..limits()
    }
}

fn volume_200() -> Contracts {
    Contracts {
        bounds: Some([[0.0, 200.0]; 3]),
        ..limits()
    }
}

fn monotonic() -> Contracts {
    Contracts {
        monotonic_z: true,
        ..limits()
    }
}

/// A move that lays nothing.
fn travel(start: Point, end: Point) -> Segment {
    let mut s = line(start, end);
    s.travel = true;
    (s.volume, s.filament) = (Volume::ZERO, Length::ZERO);
    s
}

/// A retraction as other producers may write it: it states no position.
fn retraction() -> Segment {
    let mut s = travel(NOWHERE, NOWHERE);
    s.travel = false;
    s.filament = Length::mm(-0.8);
    s
}

// --- clean files ----------------------------------------------------------------------------------

/// Every limit that a profile or a flag sets on a print.
fn all_limits() -> Contracts {
    Contracts {
        monotonic_z: true,
        min_temp: Some(180.0),
        speed_range: Some([100.0, 9000.0]),
        max_flow: Some(15.0),
        max_retraction_speed: Some(2100.0),
        max_retraction_distance: Some(1.0),
        max_travel_without_retract: Some(30.0),
        first_layer_height_range: Some([0.18, 0.3]),
        first_layer_speed_range: Some([600.0, 3000.0]),
        ..kinematics_of(10_000.0, 1_000.0, volume_200())
    }
}

/// Every program begins with axes that it has not stated yet. While it only travels, and while it primes in
/// place, that is no missing check; warnings on clean files would block `upload --print`.
#[test]
fn a_clean_file_has_no_unchecked_rule() {
    let body = "M104 S210\nM83\nG1 E2 F300\nG1 X10 Y10 F6000\nG1 Z0.2\nG1 X50 E1.5 F1200\nG1 E-0.8 F2100\n\
                G1 X10 Y20 F6000\nG1 E0.8 F2100\nG1 X50 E1.5 F1200\n";
    for start in [
        "",
        "G28\nG1 Z5 F600\n",
        "G28\nG92 E0\n",
        "G0 X0 F6000\nG0 Y0\n",
    ] {
        let r = review(&format!("{start}{body}"), &all_limits());
        assert!(
            of(&r, "not-checked").is_empty(),
            "{start}: {:?}",
            r.findings
        );
    }

    let ops = r#"{"ops":[{"op":"temperature","nozzle":210},{"op":"geometry","width":0.4,"height":0.2},
        {"op":"extruder","on":false},{"op":"move","x":10,"y":10,"z":0.2},
        {"op":"extruder","on":true},{"op":"move","x":50}]}"#;
    let design: Design = serde_json::from_str(ops).unwrap();
    let tp = resolve(&design, &ResolveParams::default());
    let r = verify(&tp, &all_limits());
    assert!(of(&r, "not-checked").is_empty(), "{:?}", r.findings);
    // Another producer may leave a start out until it matters.
    let flat = [Some(20.0), Some(0.0), None];
    let segments = vec![
        travel(NOWHERE, flat),
        travel(at(20.0, 0.0, 0.2), at(30.0, 0.0, 0.2)),
    ];
    let r = check(segments, &all_limits());
    assert!(of(&r, "not-checked").is_empty(), "{:?}", r.findings);

    let emitted = emit_stream(tp.segments.into_iter().map(Ok), &EmitParams::default())
        .unwrap()
        .join("\n");
    let r = review(&emitted, &all_limits());
    assert!(
        of(&r, "not-checked").is_empty(),
        "{emitted}: {:?}",
        r.findings
    );
}

/// The first move that deposits with the axis unknown is reported, and from there on every one.
#[test]
fn an_axis_never_stated_is_reported_when_the_program_prints_without_it() {
    let c = volume_200();
    let r = review("M83\nG1 X10 Y10 F600\nG1 X20\nG1 X30 E1\nG1 X40\n", &c);
    assert_eq!(
        unchecked(&r, "bounds"),
        [(
            2,
            "2 moves, this is the first: its Z position is unknown".to_string()
        )]
    );
    // A `G0` that pushes filament out along its way prints too, and a wipe is more than a travel.
    for source in [
        "M83\nG0 X0 Y0 F600\nG0 X30 E1\n",
        "M83\nG1 X0 Y0 F600\nG1 X30 E-1\n",
    ] {
        let r = review(source, &c);
        assert_eq!(unchecked(&r, "bounds"), [once(1, "its Z position")]);
    }
    // Material without filament, as other producers may state it, is a deposit as well.
    let mut deposit = line([Some(0.0), Some(0.0), None], [Some(9.0), Some(0.0), None]);
    deposit.filament = Length::ZERO;
    let r = check(vec![deposit], &c);
    assert_eq!(unchecked(&r, "bounds"), [once(0, "its Z position")]);
    // A move that may have printed counts too: from here on Z is missed.
    let r = review("M83\nG1 X10 Y10 E1 F600\nG1 X20\n", &c);
    assert_eq!(
        unchecked(&r, "bounds"),
        [(
            0,
            "2 moves, this is the first: its Z position is unknown".to_string()
        )]
    );
    // The first Z of a program falls from nowhere, unless it prints on the way.
    let r = review("M83\nG1 X10 Y10 F600\nG1 X20 Z0.2 E1\n", &monotonic());
    assert_eq!(unchecked(&r, "monotonic-z"), [once(1, "its start Z")]);
}

/// An axis that was stated and is unknown later is reported at once, on a travel too.
#[test]
fn an_axis_that_was_lost_is_reported_at_once() {
    let known = travel(NOWHERE, at(10.0, 10.0, 5.0));
    let up = travel([Some(10.0), Some(10.0), None], at(10.0, 10.0, 7.0));
    let r = check(vec![known.clone(), up], &monotonic());
    assert_eq!(unchecked(&r, "monotonic-z"), [once(1, "its start Z")]);

    let lost = [Some(20.0), Some(10.0), None];
    let r = check(
        vec![known.clone(), travel([Some(10.0), Some(10.0), None], lost)],
        &volume_200(),
    );
    assert_eq!(unchecked(&r, "bounds"), [once(1, "its Z position")]);
    // It is enough that a move started from it.
    let r = check(
        vec![
            travel(at(10.0, 10.0, 5.0), lost),
            travel(lost, [Some(30.0), Some(10.0), None]),
        ],
        &volume_200(),
    );
    assert_eq!(unchecked(&r, "bounds"), [once(1, "its Z position")]);
}

// --- bounds ---------------------------------------------------------------------------------------

/// F60. The known axis is judged; the ones left out are named once the program prints without them.
#[test]
fn bounds_judges_the_known_axis_and_names_the_others() {
    let r = review("G28\nG1 X500\n", &volume_200());
    let found = of(&r, "bounds");
    assert_eq!(found.len(), 1, "{:?}", r.findings);
    assert_eq!(found[0].0, Severity::Error);
    assert!(found[0].2.starts_with("X = 500"), "{}", found[0].2);
    assert!(unchecked(&r, "bounds").is_empty());
    assert!(!r.ok());
    let r = review("G28\nM83\nG1 X500 E1\n", &volume_200());
    assert_eq!(of(&r, "bounds").len(), 1, "{:?}", r.findings);
    assert_eq!(
        unchecked(&r, "bounds"),
        [once(0, "its Y position"), once(0, "its Z position")]
    );

    // Only the end counts: where the move came from is judged, or reported, with the move before it.
    let r = review("G1 X10 Y10 Z0.2\nG1 X20\n", &volume_200());
    assert!(r.findings.is_empty(), "{:?}", r.findings);
    // Nothing moves, so there is no place to check.
    let r = review("G1 E5 F300\nG4 S1\nG1 F600\n", &volume_200());
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

/// A curve from an unknown start cannot be followed, but its end is judged.
#[test]
fn bounds_of_an_arc_from_an_unknown_start() {
    let mut arc = line([None, Some(5.0), Some(0.2)], at(250.0, 5.0, 0.2));
    arc.kind = SegmentKind::Arc;
    arc.centre = Some([Length::mm(240.0), Length::mm(5.0)]);
    let r = check(vec![arc], &volume_200());
    assert_eq!(of(&r, "bounds").len(), 1, "{:?}", r.findings);
    assert_eq!(unchecked(&r, "bounds"), [once(0, "its start X")]);

    let mut arc = line([Some(5.0), None, Some(0.2)], at(15.0, 5.0, 0.2));
    arc.kind = SegmentKind::Arc;
    arc.centre = Some([Length::mm(10.0), Length::mm(5.0)]);
    let r = check(vec![arc.clone()], &volume_200());
    assert_eq!(unchecked(&r, "bounds"), [once(0, "its start Y")]);
    // The height of an arc lies between its ends, as on a straight move.
    arc.start = [Some(5.0), Some(5.0), None].map(|v| v.map(Length::mm));
    let r = check(vec![arc], &volume_200());
    assert!(unchecked(&r, "bounds").is_empty(), "{:?}", r.findings);
}

/// The start of a spline was taken for 0, a place the program never names. What emit writes is still judged.
#[test]
fn bounds_of_a_spline_from_an_unknown_start() {
    let spline = |x: f64| {
        let ops = format!(r#"{{"ops":[{{"op":"spline","points":[[{x},50,50],[60,60,60]]}}]}}"#);
        let design: Design = serde_json::from_str(&ops).unwrap();
        resolve(&design, &ResolveParams::default())
    };
    let c = Contracts {
        bounds: Some([[1.0, 100.0]; 3]),
        ..limits()
    };
    let r = verify(&spline(50.0), &c);
    assert!(of(&r, "bounds").is_empty(), "{:?}", r.findings);
    let r = verify(&spline(150.0), &c);
    assert_eq!(of(&r, "bounds").len(), 1, "{:?}", r.findings);
}

// --- flow, bead volume, speed: a deposit along a path -----------------------------------------------

/// F30, the example of ADR 0004: Y is forgotten, and the length of X alone gave 289 mm³/s.
#[test]
fn flow_is_not_judged_from_a_length_of_some_axes() {
    let r = check(
        vec![
            line(NOWHERE, [Some(11.0), None, None]),
            line([Some(11.0), None, None], [Some(11.5), Some(100.0), None]),
        ],
        &flow(1.0),
    );
    assert!(of(&r, "max-flow").is_empty(), "{:?}", r.findings);
    assert_eq!(
        unchecked(&r, "max-flow"),
        [once(0, "its start X"), once(1, "its start Y")]
    );
    assert!(r.ok());

    // From an axis that is unknown and does not move, nothing is missing.
    let r = review("M83\nG1 X0 F6000\nG1 X1 E50\n", &flow(10.0));
    assert_eq!(of(&r, "max-flow").len(), 1, "{:?}", r.findings);
    assert!(unchecked(&r, "max-flow").is_empty());
}

#[test]
fn flow_and_speed_without_a_feedrate_are_not_judged() {
    let c = Contracts {
        speed_range: Some([100.0, 6000.0]),
        ..flow(10.0)
    };
    let r = review("M83\nG1 X0 Y0 Z0.2\nG1 X10 E1\n", &c);
    for rule in ["max-flow", "speed"] {
        assert!(of(&r, rule).is_empty(), "{:?}", r.findings);
        assert_eq!(unchecked(&r, rule), [once(1, "its feedrate")]);
    }
    assert!(r.ok(), "a feedrate the file does not state is not 0");
}

/// F28. The speed is known, but not whether the move lays a bead: the machine may already stand at X10.
#[test]
fn speed_out_of_range_from_an_unknown_start_is_not_checked() {
    let c = Contracts {
        speed_range: Some([100.0, 3000.0]),
        ..limits()
    };
    let r = review("M83\nG1 X10 E5 F6000\n", &c);
    assert!(of(&r, "speed").is_empty());
    assert_eq!(unchecked(&r, "speed"), [once(0, "its start X")]);

    // With one known axis moving there is a path, whatever the others do, and speed needs no length.
    let r = review("M83\nG1 X0 F600\nG1 X10 Y10 E5 F6000\n", &c);
    assert_eq!(of(&r, "speed").len(), 1, "{:?}", r.findings);
    assert!(unchecked(&r, "speed").is_empty());
    // A speed inside the range breaks nothing, so nothing is missing.
    let r = review("M83\nG1 X10 E5 F600\n", &c);
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

/// F29.
#[test]
fn bead_volume_needs_the_length_and_the_bead() {
    let c = Contracts {
        bead_volume_tolerance: Some(0.05),
        ..limits()
    };
    let from_partly_unknown = line([Some(0.0), None, Some(0.2)], at(1.0, 50.0, 0.2));
    let mut no_bead = line(at(1.0, 50.0, 0.2), at(11.0, 50.0, 0.2));
    (no_bead.width, no_bead.height) = (None, None);
    let r = check(vec![from_partly_unknown, no_bead.clone()], &c);
    assert!(of(&r, "bead-volume").is_empty(), "{:?}", r.findings);
    assert_eq!(
        unchecked(&r, "bead-volume"),
        [
            once(0, "its start Y"),
            once(1, "its bead width"),
            once(1, "its bead height")
        ]
    );
    let mut fat = line(at(0.0, 0.0, 0.2), at(10.0, 0.0, 0.2));
    fat.volume = Volume(8.0);
    fat.filament = Length::mm(3.3);
    assert_eq!(of(&check(vec![fat], &c), "bead-volume").len(), 1);
}

// --- bead -------------------------------------------------------------------------------------------

/// F29. A bead of 0, on a move that may or may not have a path. On a known path it is an error, and so is
/// one that is not stated: the rule asks that there is one.
#[test]
fn a_bead_of_zero_from_an_unknown_start_is_not_checked() {
    for width in [None, Some(Length::ZERO)] {
        let mut s = line([None, Some(0.0), Some(0.2)], at(10.0, 0.0, 0.2));
        s.width = width;
        let r = check(vec![s.clone()], &limits());
        assert!(of(&r, "bead").is_empty(), "{:?}", r.findings);
        assert_eq!(unchecked(&r, "bead"), [once(0, "its start X")]);

        s.start[0] = Some(Length::ZERO);
        s.length = Length::mm(10.0);
        let r = check(vec![s], &limits());
        assert_eq!(of(&r, "bead").len(), 1, "{:?}", r.findings);
    }
    // A bead that is there breaks nothing, whether or not there is a path.
    let r = check(vec![line(NOWHERE, at(10.0, 0.0, 0.2))], &limits());
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

// --- monotonic-z ------------------------------------------------------------------------------------

/// F29.
#[test]
fn monotonic_z_needs_z_and_nothing_else() {
    let r = review("G1 X5\nG1 Z0.4\nG1 X10 Y10 Z0.2\n", &monotonic());
    assert!(unchecked(&r, "monotonic-z").is_empty(), "{:?}", r.findings);
    let found = of(&r, "monotonic-z");
    assert_eq!(found.len(), 1, "X and Y do not matter: {:?}", r.findings);
    assert_eq!(found[0].1, Some(2));
}

/// The fall between the control points is there wherever the spline started.
#[test]
fn a_spline_from_an_unknown_z_still_shows_its_own_fall() {
    let c = monotonic();
    let spline = |points: [[f64; 3]; 2]| {
        let mut s = line([Some(0.0), Some(0.0), None], points[1].map(Some));
        s.kind = SegmentKind::Spline;
        s.control_points = Some(points.map(|p| p.map(Length::mm)).to_vec());
        s
    };
    let r = check(vec![spline([[10.0, 0.0, 5.0], [20.0, 0.0, 3.0]])], &c);
    assert_eq!(of(&r, "monotonic-z").len(), 1, "{:?}", r.findings);
    let r = check(vec![spline([[10.0, 0.0, 3.0], [20.0, 0.0, 5.0]])], &c);
    assert!(of(&r, "monotonic-z").is_empty(), "{:?}", r.findings);
    assert_eq!(unchecked(&r, "monotonic-z"), [once(0, "its start Z")]);
}

// --- retraction -------------------------------------------------------------------------------------

/// F31.
#[test]
fn a_wipe_from_an_unknown_start_is_not_a_retraction_in_place() {
    let c = Contracts {
        max_retraction_speed: Some(1800.0),
        max_retraction_distance: Some(0.5),
        ..limits()
    };
    let rules = ["retraction-speed", "retraction-distance"];
    let r = review("M83\nG1 X10 E-1 F3000\n", &c);
    for rule in rules {
        assert!(of(&r, rule).is_empty(), "{:?}", r.findings);
        assert_eq!(unchecked(&r, rule), [once(0, "its start X")]);
    }
    assert!(r.ok());

    // A retraction in place is one wherever it happens.
    let r = review("M83\nG1 E-1 F3000\n", &c);
    for rule in rules {
        assert_eq!(of(&r, rule).len(), 1, "{:?}", r.findings);
        assert!(unchecked(&r, rule).is_empty());
    }
    // Filament that comes back without a deposit is held to the speed too.
    let mut unretract = retraction();
    (unretract.filament, unretract.speed) = (Length::mm(1.0), Feedrate(3000.0));
    let r = check(vec![unretract.clone()], &c);
    assert_eq!(of(&r, "retraction-speed").len(), 1, "{:?}", r.findings);
    unretract.end[0] = Some(Length::mm(10.0));
    let r = check(vec![unretract], &c);
    assert!(of(&r, "retraction-speed").is_empty(), "{:?}", r.findings);
    assert_eq!(unchecked(&r, "retraction-speed"), [once(0, "its start X")]);
    // Its speed needs a feedrate, its distance does not.
    let r = review("M83\nG1 E-1\n", &c);
    assert_eq!(unchecked(&r, "retraction-speed"), [once(0, "its feedrate")]);
    assert_eq!(of(&r, "retraction-distance").len(), 1);
    // A wipe with a known path stays out of both, and one inside the limits breaks neither.
    let r = review("M83\nG1 X0 F3000\nG1 X10 Y5 E-1\nG1 Z5 E-0.1 F600\n", &c);
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

/// F29. The known part of the way is a lower bound, so a run that is too long already is still found.
#[test]
fn a_travel_run_with_an_unknown_part() {
    let c = Contracts {
        max_travel_without_retract: Some(30.0),
        ..limits()
    };
    let print = line(at(0.0, 0.0, 0.2), at(10.0, 0.0, 0.2));
    let from = |x| [Some(x), None, Some(0.2)];

    let r = check(
        vec![print.clone(), travel(from(10.0), at(15.0, 90.0, 0.2))],
        &c,
    );
    assert!(of(&r, "travel-without-retraction").is_empty());
    assert_eq!(
        unchecked(&r, "travel-without-retraction"),
        [once(1, "its start Y")]
    );

    let r = check(
        vec![print.clone(), travel(from(10.0), at(60.0, 90.0, 0.2))],
        &c,
    );
    let found = of(&r, "travel-without-retraction");
    assert_eq!(found.len(), 1, "{:?}", r.findings);
    assert!(found[0].2.contains("at least 50.000 mm"), "{}", found[0].2);
    assert!(unchecked(&r, "travel-without-retraction").is_empty());

    // Every known axis counts.
    let start = [Some(10.0), Some(0.0), None];
    let r = check(vec![print.clone(), travel(start, at(40.0, 40.0, 0.4))], &c);
    let found = of(&r, "travel-without-retraction");
    assert!(found[0].2.contains("at least 50.000 mm"), "{}", found[0].2);
    let start = [None, Some(0.0), Some(0.2)];
    let r = check(vec![print.clone(), travel(start, at(10.0, 0.0, 40.2))], &c);
    let found = of(&r, "travel-without-retraction");
    assert!(found[0].2.contains("at least 40.000 mm"), "{}", found[0].2);

    // Printing starts a new run, and that one is known.
    let r = check(
        vec![
            print.clone(),
            travel(from(10.0), at(15.0, 0.0, 0.2)),
            line(at(15.0, 0.0, 0.2), at(20.0, 0.0, 0.2)),
            travel(at(20.0, 0.0, 0.2), at(60.0, 0.0, 0.2)),
        ],
        &c,
    );
    let found = of(&r, "travel-without-retraction");
    assert_eq!(found.len(), 1, "{:?}", r.findings);
    assert!(found[0].2.contains("distance 40.000 mm"), "{}", found[0].2);
    // An unknown part stays in the run when a known one follows.
    let r = check(
        vec![
            print.clone(),
            travel(from(10.0), at(30.0, 0.0, 0.2)),
            travel(at(30.0, 0.0, 0.2), at(50.0, 0.0, 0.2)),
        ],
        &c,
    );
    let found = of(&r, "travel-without-retraction");
    assert!(found[0].2.contains("at least 40.000 mm"), "{}", found[0].2);

    // A full circle ends where it starts, and is long all the same. What it climbs is not known.
    let mut circle = travel([Some(10.0), Some(0.0), None], at(10.0, 0.0, 0.4));
    circle.kind = SegmentKind::Arc;
    circle.centre = Some([Length::mm(50.0), Length::ZERO]);
    let r = check(vec![print, circle], &c);
    let found = of(&r, "travel-without-retraction");
    assert_eq!(found.len(), 1, "{:?}", r.findings);
    assert!(found[0].2.contains("at least 251.327 mm"), "{}", found[0].2);
}

// --- first layer ------------------------------------------------------------------------------------

/// F28, F29.
#[test]
fn first_layer_rules_name_what_is_missing() {
    let c = Contracts {
        first_layer_height_range: Some([0.25, 0.3]),
        first_layer_speed_range: Some([300.0, 1000.0]),
        ..limits()
    };
    let rules = ["first-layer-height", "first-layer-speed"];
    for (source, segment, missing) in [
        ("M83\nG1 X0 F6000\nG1 X10 E1\n", 1, "its Z position"),
        ("M83\nG1 Z0.2 F6000\nG1 X10 E1\n", 1, "its start X"),
    ] {
        let r = review(source, &c);
        for rule in rules {
            assert!(of(&r, rule).is_empty(), "{:?}", r.findings);
            assert_eq!(unchecked(&r, rule), [once(segment, missing)], "{source}");
        }
    }
    let r = review("M83\nG1 X0 Y0 Z0.2\nG1 X10 E1\n", &c);
    assert_eq!(of(&r, "first-layer-height").len(), 1, "{:?}", r.findings);
    assert!(of(&r, "first-layer-speed").is_empty(), "{:?}", r.findings);
    assert_eq!(
        unchecked(&r, "first-layer-speed"),
        [once(1, "its feedrate")]
    );

    // The first move may have printed at 0.1 or primed there, so it is open whether 0.2 is the lowest layer.
    let r = review("M83\nG1 X5 Z0.1 E1 F600\nG1 Z0.2 F6000\nG1 X10 E1\n", &c);
    for rule in rules {
        assert!(of(&r, rule).is_empty(), "{:?}", r.findings);
        let mut open = vec![once(2, "which printed layer is the lowest")];
        if rule == "first-layer-height" {
            open.insert(0, once(0, "its start X"));
            open.insert(1, once(0, "its start Z"));
        }
        assert_eq!(unchecked(&r, rule), open, "{:?}", r.findings);
    }

    // A layer above the first is not judged, and neither is a layer that a lower one replaces.
    let r = review(
        "M83\nG1 Z0.9 F600\nG1 X10 E1 F6000\nG1 Y0 Z0.28\nG1 X0 E1 F600\n",
        &c,
    );
    assert!(
        unchecked(&r, "first-layer-speed").is_empty(),
        "{:?}",
        r.findings
    );
}

/// A check of the first layer is dropped only for a layer below it. Another bead on the same layer proves
/// nothing about the move that was not checked.
#[test]
fn an_open_first_layer_check_is_dropped_only_for_a_lower_layer() {
    let speed = Contracts {
        first_layer_speed_range: Some([300.0, 1500.0]),
        ..limits()
    };
    let height = Contracts {
        first_layer_height_range: Some([0.25, 0.3]),
        ..limits()
    };
    let fast_then =
        |z: &str| format!("M83\nG1 Z0.2 F600\nG1 X50 E2 F6000\nG1 {z}F600\nG1 X90 E1\n");
    let start = [once(1, "its start X")];
    // The same layer.
    let r = review(&fast_then(""), &speed);
    assert_eq!(
        unchecked(&r, "first-layer-speed"),
        start,
        "{:?}",
        r.findings
    );
    let r = review(&fast_then(""), &height);
    assert_eq!(
        unchecked(&r, "first-layer-height"),
        start,
        "{:?}",
        r.findings
    );
    assert_eq!(of(&r, "first-layer-height").len(), 1);
    // A layer above: the open move may be on the first one, so this one is not judged either.
    let r = review(&fast_then("Z0.4 "), &speed);
    assert_eq!(
        unchecked(&r, "first-layer-speed"),
        start,
        "{:?}",
        r.findings
    );
    // A layer below: whatever the open move did, it was not on the first layer.
    let r = review(&fast_then("Z0.1 "), &speed);
    assert!(r.findings.is_empty(), "{:?}", r.findings);

    // The same for a feedrate that is missing on a bead that is known.
    let no_feed = |z: f64| {
        let mut s = line(at(0.0, 0.0, z), at(10.0, 0.0, z));
        s.speed = Feedrate::ZERO;
        s
    };
    let bead = |z: f64| line(at(10.0, 0.0, z), at(20.0, 0.0, z));
    let r = check(vec![no_feed(0.2), bead(0.2)], &speed);
    assert_eq!(
        unchecked(&r, "first-layer-speed"),
        [once(0, "its feedrate")]
    );
    let r = check(vec![no_feed(0.2), bead(0.1)], &speed);
    assert!(unchecked(&r, "first-layer-speed").is_empty());
    // At an unknown Z it may be the lowest of all, whatever comes later.
    let mut nowhere = line([Some(0.0), Some(0.0), None], [Some(10.0), Some(0.0), None]);
    nowhere.speed = Feedrate(6000.0);
    let r = check(vec![nowhere, bead(0.2), bead(0.1)], &speed);
    assert_eq!(
        unchecked(&r, "first-layer-speed"),
        [once(0, "its Z position")]
    );
    // The lowest of several open moves decides, not the last.
    let open = |z: f64| line([None, Some(0.0), Some(z)], at(10.0, 0.0, z));
    let slow = Contracts {
        first_layer_speed_range: Some([300.0, 600.0]),
        ..limits()
    };
    let r = check(vec![open(0.1), open(0.3), bead(0.2)], &slow);
    assert!(of(&r, "first-layer-speed").is_empty(), "{:?}", r.findings);
    // Dropping them leaves the checks of other rules alone.
    let c = Contracts {
        max_flow: Some(10.0),
        ..speed.clone()
    };
    let r = check(vec![no_feed(0.2), bead(0.1)], &c);
    assert_eq!(unchecked(&r, "max-flow"), [once(0, "its feedrate")]);
}

// --- kinematics ------------------------------------------------------------------------------------

fn kinematics_of(acceleration: f64, junction: f64, rest: Contracts) -> Contracts {
    Contracts {
        kinematics: Some(KinematicContracts {
            max_acceleration_mm_s2: Some(acceleration),
            max_junction_velocity_mm_s: Some(junction),
        }),
        ..rest
    }
}

fn kinematics() -> Contracts {
    kinematics_of(500.0, 8.0, limits())
}

#[test]
fn peak_acceleration_needs_the_radius_and_the_feedrate() {
    let arc = |start: Point, speed| {
        let mut s = line(start, at(0.0, 5.0, 0.2));
        s.kind = SegmentKind::Arc;
        s.centre = Some([Length::ZERO; 2]);
        s.length = Length::mm(5.0 * std::f64::consts::FRAC_PI_2);
        s.speed = Feedrate(speed);
        s
    };
    let known = at(5.0, 0.0, 0.2);
    let r = check(
        vec![arc([None, Some(0.0), Some(0.2)], 6000.0)],
        &kinematics(),
    );
    assert_eq!(unchecked(&r, "peak-acceleration"), [once(0, "its start X")]);
    let r = check(
        vec![arc([Some(5.0), None, Some(0.2)], 6000.0)],
        &kinematics(),
    );
    assert_eq!(unchecked(&r, "peak-acceleration"), [once(0, "its start Y")]);
    let r = check(
        vec![arc([Some(5.0), Some(0.0), None], 6000.0)],
        &kinematics(),
    );
    assert_eq!(of(&r, "peak-acceleration").len(), 1, "{:?}", r.findings);
    let r = check(vec![arc(known, 0.0)], &kinematics());
    assert_eq!(
        unchecked(&r, "peak-acceleration"),
        [once(0, "its feedrate")]
    );
    let r = check(vec![arc(known, 6000.0)], &kinematics());
    assert_eq!(of(&r, "peak-acceleration").len(), 1, "{:?}", r.findings);
}

#[test]
fn a_junction_needs_both_directions_and_both_speeds() {
    let a = line(at(0.0, 0.0, 0.2), at(10.0, 0.0, 0.2));
    let b = line(at(10.0, 0.0, 0.2), at(10.0, 10.0, 0.2));
    let run = |segments| check(segments, &kinematics());

    // Y is forgotten between the two, then the third move starts from a known place again.
    let forgot = line([Some(10.0), None, Some(0.2)], at(12.0, 10.0, 0.2));
    let c = line(at(12.0, 10.0, 0.2), at(12.0, 0.0, 0.2));
    let r = run(vec![a.clone(), forgot, c]);
    assert!(of(&r, "junction-velocity").is_empty(), "{:?}", r.findings);
    assert_eq!(
        unchecked(&r, "junction-velocity"),
        [
            once(1, "its start Y"),
            once(2, "the direction of the move before it")
        ]
    );

    let (mut slow_a, mut slow_b) = (a.clone(), b.clone());
    slow_a.speed = Feedrate::ZERO;
    slow_b.speed = Feedrate::ZERO;
    let r = run(vec![slow_a, b.clone()]);
    assert_eq!(
        unchecked(&r, "junction-velocity"),
        [once(1, "the feedrate of the move before it")]
    );
    let r = run(vec![a.clone(), slow_b]);
    assert_eq!(
        unchecked(&r, "junction-velocity"),
        [once(1, "its feedrate")]
    );

    assert_eq!(of(&run(vec![a, b]), "junction-velocity").len(), 1);
    // An axis that is unknown and stays where it is does not hide the corner.
    let r = run(vec![
        line([Some(0.0), Some(0.0), None], [Some(10.0), Some(0.0), None]),
        line([Some(10.0), Some(0.0), None], [Some(10.0), Some(9.0), None]),
        line([Some(10.0), Some(9.0), None], [Some(10.0), Some(0.0), None]),
    ]);
    assert_eq!(of(&r, "junction-velocity").len(), 2, "{:?}", r.findings);
    // Whether two moves touch needs every axis that either of them states.
    let flat = |start: [f64; 2], end: [f64; 2], from: Option<f64>, to: Option<f64>| {
        let point = |p: [f64; 2], z| [Some(p[0]), Some(p[1]), z];
        line(point(start, from), point(end, to))
    };
    let r = run(vec![
        flat([0.0, 0.0], [10.0, 0.0], Some(0.2), None),
        flat([10.0, 0.0], [10.0, 9.0], Some(0.2), Some(0.2)),
    ]);
    assert_eq!(
        unchecked(&r, "junction-velocity"),
        [once(1, "the Z where the move before it ended")]
    );
    let r = run(vec![
        flat([0.0, 0.0], [10.0, 0.0], Some(0.2), Some(0.2)),
        flat([10.0, 0.0], [10.0, 9.0], None, None),
    ]);
    assert_eq!(unchecked(&r, "junction-velocity"), [once(1, "its start Z")]);
    // The first move of a file and one after a gap have no junction to check.
    let r = run(vec![
        line(NOWHERE, at(0.0, 0.0, 0.2)),
        line(at(5.0, 5.0, 0.2), at(9.0, 5.0, 0.2)),
    ]);
    assert!(unchecked(&r, "junction-velocity").is_empty());
}

// --- rotary -----------------------------------------------------------------------------------------

#[test]
fn rotary_rules_need_the_time_and_the_place() {
    let c = Contracts {
        rotary: Some(RotaryContracts {
            max_rotary_feed_deg_min: Some(1.0),
            envelope_mm: Some([[-500.0, 500.0]; 3]),
            ..RotaryContracts::default()
        }),
        ..limits()
    };
    let tilted = |start, speed| {
        let mut s = line(start, at(20.0, 0.0, 0.2));
        s.orientation = Some([1.0, 0.0, 0.0]);
        s.speed = Feedrate(speed);
        s
    };
    let first = line(at(0.0, 0.0, 0.2), at(10.0, 0.0, 0.2));
    let known = at(10.0, 0.0, 0.2);
    for (start, speed, missing) in [
        ([Some(10.0), None, Some(0.2)], 600.0, "its start Y"),
        (known, 0.0, "its feedrate"),
    ] {
        let r = check(vec![first.clone(), tilted(start, speed)], &c);
        assert!(of(&r, "rotary-feed").is_empty(), "{:?}", r.findings);
        assert_eq!(unchecked(&r, "rotary-feed"), [once(1, missing)]);
    }
    let r = check(vec![first, tilted(known, 600.0)], &c);
    assert!(!of(&r, "rotary-feed").is_empty(), "{:?}", r.findings);

    let r = check(vec![line(NOWHERE, [Some(900.0), Some(0.0), None])], &c);
    assert_eq!(
        unchecked(&r, "orientation-reachability"),
        [once(0, "its Z position")]
    );
    let r = check(vec![line(NOWHERE, at(900.0, 0.0, 0.0))], &c);
    assert_eq!(of(&r, "orientation-reachability").len(), 1);
}

// --- rules about what the IR itself says ----------------------------------------------------------

/// Emit writes nothing for a move that states no position, so the machine still stands where the last
/// stated end left it, and cuts across from there.
#[test]
fn a_gap_is_found_across_moves_that_state_no_position() {
    let to_20 = line(NOWHERE, at(20.0, 0.0, 0.2));
    let from_60 = line(at(60.0, 0.0, 0.2), at(80.0, 0.0, 0.2));
    let mut dwell = travel(NOWHERE, NOWHERE);
    (dwell.kind, dwell.dwell_s) = (SegmentKind::Dwell, Some(1.0));
    for between in [vec![], vec![dwell.clone()], vec![retraction(), dwell]] {
        let n = between.len();
        let segments = [vec![to_20.clone()], between, vec![from_60.clone()]].concat();
        let r = check(segments, &limits());
        let found = of(&r, "continuity");
        assert_eq!(found.len(), 1, "{:?}", r.findings);
        assert_eq!(found[0].1, Some(n + 1));
        assert!(unchecked(&r, "continuity").is_empty());
    }
}

/// After a command that may move the machine, like `T1`, an importer may forget the position. The next move
/// has no start to compare: that is reported, and never a gap.
#[test]
fn a_forgotten_position_is_no_gap() {
    let r = check(
        vec![
            line(NOWHERE, at(20.0, 0.0, 0.2)),
            retraction(),
            travel([None, None, Some(0.2)], [Some(60.0), None, Some(0.2)]),
            line([Some(60.0), None, Some(0.2)], at(60.0, 9.0, 0.2)),
            line(at(60.0, 9.0, 0.2), at(70.0, 9.0, 0.2)),
        ],
        &limits(),
    );
    assert!(of(&r, "continuity").is_empty(), "{:?}", r.findings);
    assert_eq!(
        unchecked(&r, "continuity"),
        [once(2, "its start X"), once(3, "its start Y")]
    );
    // Where a move before ended is unknown if none ever said.
    let r = check(
        vec![
            line(NOWHERE, [Some(20.0), Some(0.0), None]),
            line(at(20.0, 0.0, 0.2), at(30.0, 0.0, 0.2)),
        ],
        &limits(),
    );
    assert_eq!(
        unchecked(&r, "continuity"),
        [once(1, "the Z where the move before it ended")]
    );
    // Verbatim G-code says for itself that it is not checked.
    let mut verbatim = travel(NOWHERE, NOWHERE);
    (verbatim.kind, verbatim.manual_gcode) = (SegmentKind::ManualGcode, Some("G28".into()));
    let r = check(
        vec![
            line(NOWHERE, at(20.0, 0.0, 0.2)),
            verbatim,
            line(at(60.0, 0.0, 0.2), at(70.0, 0.0, 0.2)),
        ],
        &limits(),
    );
    assert_eq!(r.findings.len(), 1, "{:?}", r.findings);
}

/// Without a start the IR states no length, and no rule uses the number that stands there. So there is
/// nothing to compare, and the first move of every design is not a finding.
#[test]
fn a_length_from_an_unknown_start_is_neither_judged_nor_reported() {
    let mut s = line([None, Some(0.0), None], at(10.0, 5.0, 0.2));
    let r = check(vec![s.clone()], &limits());
    assert!(r.findings.is_empty(), "{:?}", r.findings);

    // The same for an arc that climbs from an unknown height.
    s.start = [Some(Length::mm(10.0)), Some(Length::mm(0.0)), None];
    s.end = at(0.0, 10.0, 5.0).map(|v| v.map(Length::mm));
    s.kind = SegmentKind::Arc;
    s.centre = Some([Length::ZERO; 2]);
    s.length = Length::mm((10.0 * std::f64::consts::FRAC_PI_2).hypot(5.0));
    let r = check(vec![s], &limits());
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

/// No temperature is not an unknown value here: the rule asks that one was set.
#[test]
fn cold_extrusion_still_fails_without_a_temperature() {
    let c = Contracts {
        min_temp: Some(180.0),
        ..limits()
    };
    let r = review("M83\nG1 X10 E5 F600\n", &c);
    assert_eq!(of(&r, "cold-extrusion").len(), 1, "{:?}", r.findings);
    assert!(unchecked(&r, "cold-extrusion").is_empty());
}

// --- the report -------------------------------------------------------------------------------------

/// One line for each rule and value, with the first place and the count, after the other findings.
#[test]
fn many_moves_give_one_finding() {
    let lost = |x: f64| line([Some(x), None, None], [Some(x + 1.0), Some(5.0), None]);
    let n = 10_000;
    let segments = (0..n).map(|i| Ok(lost(f64::from(i))));
    let c = Contracts {
        bounds: Some([[0.0, 9_999.5], [0.0, 10.0], [0.0, 10.0]]),
        ..flow(10.0)
    };
    let r = verify_stream(segments, &c).unwrap();
    assert_eq!(
        unchecked(&r, "max-flow"),
        [(
            0,
            "10000 moves, this is the first: its start Y is unknown".to_string()
        )]
    );
    assert_eq!(unchecked(&r, "bounds").len(), 1, "{:?}", r.findings);
    assert_eq!(of(&r, "bounds").len(), 1);
    assert_eq!(r.findings[0].rule, "bounds");
    assert!(r.findings.len() < 10, "{:?}", r.findings);
    assert!(r.rules_evaluated.contains(&"not-checked".to_string()));
}

/// A limit that is not set, or not a number, is not in force, so there is no check to miss.
#[test]
fn only_rules_in_force_are_reported() {
    let source = "M83\nG1 X10 E5\nG1 X20 E5\n";
    for c in [limits(), flow(f64::NAN)] {
        let r = review(source, &c);
        assert!(r.findings.is_empty(), "{:?}", r.findings);
    }
}

// --- the gate of the optimiser -----------------------------------------------------------------------

/// A check that could not be made in the input either neither accepts nor rejects a rewrite.
#[test]
fn the_gate_does_not_count_checks_that_the_input_did_not_allow() {
    let run = |start: Point| {
        vec![
            line(start, at(10.0, 0.0, 0.2)),
            line(at(10.0, 0.0, 0.2), at(20.0, 0.0, 0.2)),
            line(at(20.0, 0.0, 0.2), at(20.0, 10.0, 0.2)),
        ]
    };
    let c = Contracts {
        bounds: Some([[0.0, 100.0]; 3]),
        speed_range: Some([1000.0, 6000.0]),
        ..flow(100.0)
    };
    for mode in ALL_MODES {
        for start in [NOWHERE, [Some(0.0), None, Some(0.2)]] {
            let input = toolpath(run(start));
            assert!(verify(&input, &c).ok());
            assert!(!unchecked(&verify(&input, &c), "max-flow").is_empty());
            // Shaping slows the corner below 1000 mm/min: the reason to refuse is a speed that is known.
            let gated = apply_gated(&input, &c, mode, None);
            let shaped = mode != OptimizeMode::Safe;
            assert_eq!(gated.accepted, !shaped, "{mode:?} {start:?}");
            assert_eq!(
                gated.new_error_rules,
                if shaped { vec!["speed"] } else { vec![] }
            );
            if shaped {
                assert_eq!(gated.toolpath, input);
            }
            let free = apply_gated(&input, &flow(100.0), mode, None);
            assert!(free.accepted, "{mode:?}: {:?}", free.new_error_rules);
        }
    }
}

/// `max` splits a move to coast at its end. From an unknown start its flow is not judged, so the declared
/// length has to show that the parts are no worse: here rounding lifts one over a ceiling the whole meets.
#[test]
fn the_gate_compares_moves_from_an_unknown_start_by_their_declared_length() {
    let mut s = line([None, Some(0.0), None], [Some(40.0), Some(40.0), None]);
    s.volume = Volume(4.218833804356158);
    s.filament = Length::mm(1.7539740591012172);
    s.speed = Feedrate(3000.0);
    let input = toolpath(vec![s]);
    let at_the_ceiling = 5.2735422554451965;
    let gated = |max| apply_gated(&input, &flow(max), OptimizeMode::Max, None);
    let tight = gated(at_the_ceiling);
    assert!(!tight.accepted);
    assert_eq!(tight.new_error_rules, ["max-flow"]);
    assert_eq!(tight.toolpath, input);
    // Above it nothing changes, and over it the input was no better.
    assert!(gated(at_the_ceiling * 1.001).accepted);
    assert!(gated(at_the_ceiling * 0.999).accepted);
    // The same for a known start, where the flow is judged.
    let known = toolpath(vec![line(at(0.0, 0.0, 0.2), at(10.0, 0.0, 0.2))]);
    let gated = apply_gated(&known, &flow(0.1), OptimizeMode::Max, None);
    assert!(gated.accepted, "{:?}", gated.new_error_rules);

    // A bead volume that is held exactly is off by a rounding after the split.
    let mut s = line([None, Some(0.0), None], [Some(40.0), Some(6.0), None]);
    s.volume = Volume(6.0 * 0.4 * 0.2);
    let exact = Contracts {
        bead_volume_tolerance: Some(0.0),
        ..limits()
    };
    let gated = apply_gated(&toolpath(vec![s]), &exact, OptimizeMode::Max, None);
    assert_eq!(gated.new_error_rules, ["bead-volume"]);
}

/// Only flow and bead volume are compared by the declared length. Where the parts of a split move lie says
/// nothing about it.
#[test]
fn the_gate_compares_no_positions_by_the_declared_length() {
    let from = |x| [Some(x), None, Some(0.2)];
    let input = toolpath(vec![
        line(from(0.0), at(20.0, 0.0, 0.2)),
        travel(from(20.0), at(40.0, 0.0, 0.2)),
    ]);
    let gated = apply_gated(&input, &limits(), OptimizeMode::Max, None);
    assert!(gated.accepted, "{:?}", gated.new_error_rules);
    assert_ne!(gated.toolpath, input);
}

/// A rewrite may not add a place that cannot be checked: an error there would be hidden. Here the lift that
/// `max` puts before a travel stands at a Y that nobody knows.
#[test]
fn the_gate_refuses_a_check_that_the_rewrite_makes_impossible() {
    let mut hop = travel([Some(20.0), None, Some(0.2)], at(40.0, 0.0, 0.2));
    let input = toolpath(vec![travel(NOWHERE, at(20.0, 5.0, 0.2)), hop.clone()]);
    assert!(unchecked(&verify(&input, &volume_200()), "bounds").is_empty());
    let gated = apply_gated(&input, &volume_200(), OptimizeMode::Max, None);
    assert!(!gated.accepted);
    assert_eq!(gated.new_error_rules, ["not-checked"]);
    assert_eq!(gated.toolpath, input);

    // Without the limit there is nothing to check, nor with one that is no number, and with a known Y nothing is hidden.
    let no_number = Contracts {
        bounds: Some([[f64::NAN; 2]; 3]),
        ..limits()
    };
    for c in [limits(), no_number] {
        assert!(apply_gated(&input, &c, OptimizeMode::Max, None).accepted);
    }
    hop.start[1] = Some(Length::mm(5.0));
    hop.length = Length::mm(20f64.hypot(5.0));
    let known = toolpath(vec![travel(NOWHERE, at(20.0, 5.0, 0.2)), hop]);
    assert!(apply_gated(&known, &volume_200(), OptimizeMode::Max, None).accepted);
}

/// A rule that gives warnings never blocks a rewrite, so neither does a check of it that is not made.
#[test]
fn the_gate_ignores_an_unchecked_rule_that_only_warns() {
    let input = toolpath(vec![
        line([Some(0.0), Some(0.0), None], [Some(10.0), Some(0.0), None]),
        line(
            [Some(10.0), Some(0.0), None],
            [Some(10.0), Some(10.0), None],
        ),
    ]);
    // Shaping slows the corner to a speed that would be too low on the first layer, if this is the first.
    let c = Contracts {
        first_layer_speed_range: Some([1000.0, 3000.0]),
        ..limits()
    };
    assert!(verify(&input, &c).findings.is_empty());
    let gated = apply_gated(&input, &c, OptimizeMode::Balanced, None);
    assert!(gated.accepted, "{:?}", gated.new_error_rules);
    assert!(!unchecked(&verify(&gated.toolpath, &c), "first-layer-speed").is_empty());
}
