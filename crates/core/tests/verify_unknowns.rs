//! What `verify` does when a value a rule needs is unknown (#411): it reports the check as not made, once
//! for each rule and value, and judges nothing from the part that is known. One test for each rule, and for
//! each the control that it still judges what it can.
//!
//! Imported G-code is used where import produces the case; a hand-built segment where only other producers do.

use dry_core::verify::{KinematicContracts, RotaryContracts};
use dry_core::{
    apply_gated, import_gcode, resolve, verify, verify_stream, Contracts, Design, Feedrate,
    GcodeImportParams, Length, OptimizeMode, Report, ResolveParams, Segment, SegmentKind, Severity,
    Toolpath, Volume,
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

// --- bounds ---------------------------------------------------------------------------------------

/// F60. The known axis is judged; the ones left out are named.
#[test]
fn bounds_judges_the_known_axis_and_names_the_others() {
    let r = review("G28\nG1 X500\n", &volume_200());
    let found = of(&r, "bounds");
    assert_eq!(found.len(), 1, "{:?}", r.findings);
    assert_eq!(found[0].0, Severity::Error);
    assert!(found[0].2.starts_with("X = 500"), "{}", found[0].2);
    assert_eq!(
        unchecked(&r, "bounds"),
        [once(0, "its Y position"), once(0, "its Z position")]
    );
    assert!(!r.ok());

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
    let c = Contracts {
        monotonic_z: true,
        ..limits()
    };
    let r = review("G1 X5\nG1 Z0.4\nG1 X10 Y10 Z0.2\n", &c);
    assert_eq!(unchecked(&r, "monotonic-z"), [once(1, "its start Z")]);
    let found = of(&r, "monotonic-z");
    assert_eq!(found.len(), 1, "X and Y do not matter: {:?}", r.findings);
    assert_eq!(found[0].1, Some(2));
}

/// The fall between the control points is there wherever the spline started.
#[test]
fn a_spline_from_an_unknown_z_still_shows_its_own_fall() {
    let c = Contracts {
        monotonic_z: true,
        ..limits()
    };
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
    let travel = |start, end| {
        let mut s = line(start, end);
        s.travel = true;
        (s.volume, s.filament) = (Volume::ZERO, Length::ZERO);
        s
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

    let r = check(vec![print, travel(from(10.0), at(60.0, 90.0, 0.2))], &c);
    let found = of(&r, "travel-without-retraction");
    assert_eq!(found.len(), 1, "{:?}", r.findings);
    assert!(found[0].2.contains("at least 50.000 mm"), "{}", found[0].2);
    assert!(unchecked(&r, "travel-without-retraction").is_empty());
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

// --- kinematics ------------------------------------------------------------------------------------

fn kinematics() -> Contracts {
    Contracts {
        kinematics: Some(KinematicContracts {
            max_acceleration_mm_s2: Some(500.0),
            max_junction_velocity_mm_s: Some(8.0),
        }),
        ..limits()
    }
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

/// A position lost between two moves hides a gap. At the first move there is nothing before it.
#[test]
fn continuity_reports_a_position_lost_on_the_way() {
    let a = line(NOWHERE, at(10.0, 0.0, 0.2));
    let lost = line([Some(10.0), None, Some(0.2)], [Some(12.0), None, Some(0.2)]);
    let again = line(at(12.0, 7.0, 0.2), at(13.0, 7.0, 0.2));
    let r = check(vec![a.clone(), lost, again], &limits());
    assert!(of(&r, "continuity").is_empty(), "{:?}", r.findings);
    assert_eq!(
        unchecked(&r, "continuity"),
        [
            once(1, "its start Y"),
            once(2, "the Y where the move before it ended")
        ]
    );
    let r = check(
        vec![a, line(at(50.0, 0.0, 0.2), at(60.0, 0.0, 0.2))],
        &limits(),
    );
    assert_eq!(of(&r, "continuity").len(), 1, "the X gap: {:?}", r.findings);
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

/// Warnings about checks that were not made neither accept nor reject a rewrite.
#[test]
fn the_gate_does_not_count_checks_that_were_not_made() {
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
