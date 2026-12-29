//! Containment: outputs that were unsafe are switched off until they are properly fixed, and these
//! tests hold them off.
//!
//! * **Arc fitting.** `arc_fit` checks only the vertices of a run against the fitted circle, never how
//!   far each chord lies from the arc that replaces it. The four corners of a square lie on one circle,
//!   so four `G1` sides became one full-circle `G3`. No optimisation pipeline may run it.
//! * **ABB RAPID.** The emitter writes mm/min as mm/s `speeddata`, defaults to a tool-up pose and drops
//!   splines and manual g-code. Every public route to it must refuse before a byte is written.
//! * **Lathe generation, helical pocket entry, 5-axis g-code for rotary tables, and rewrites that raise
//!   the cuts of a CNC program** (#386). The routes of the command line are tested in
//!   `crates/cli/tests/refused_features.rs`.

use dry_core::sdk::DesignBuilder;
use dry_core::{
    apply_gated, balanced_pipeline, emit_gcode_chunks, emit_stream, emit_stream_to_writer,
    generate_lathe_facing_ops, generate_lathe_od_turning_ops, import_gcode_with_map, max_pipeline,
    optimize_aggressive_pipeline, optimize_pipeline, pocket_stepped_ops, resolve, safe_pipeline,
    try_pocket_design, try_pocket_ops, CncFrame, Contracts, Design, EmitParams, FirmwareFlavor,
    GcodeImportParams, Kinematics, LatheFacingParams, LatheTurningParams, OptimizeMode,
    PocketOptions, Profile, ProgramKind, ResolveParams, SegmentKind, Toolpath,
};

const CORNERS: [(f64, f64); 5] = [
    (0.0, 0.0),
    (20.0, 0.0),
    (20.0, 20.0),
    (0.0, 20.0),
    (0.0, 0.0),
];

/// The 20 mm square that used to come back as `G3 X0 Y0 I10 J10`.
fn square() -> Toolpath {
    let moves: Vec<String> = CORNERS
        .iter()
        .map(|(x, y)| format!(r#"{{"op":"move","x":{x},"y":{y},"z":0.2}}"#))
        .collect();
    let design: Design = serde_json::from_str(&format!(
        r#"{{"ops":[{{"op":"geometry","width":0.6,"height":0.2}},{{"op":"extruder","on":true}},{}]}}"#,
        moves.join(",")
    ))
    .unwrap();
    resolve(&design, &ResolveParams::default())
}

/// The square is still a square: only straight segments, and every corner visited in order.
fn assert_still_a_square(label: &str, tp: &Toolpath) {
    assert!(
        tp.segments.iter().all(|s| s.kind != SegmentKind::Arc),
        "{label} turned a square into an arc: {:#?}",
        tp.segments
    );
    let mut ends = tp
        .segments
        .iter()
        .filter_map(|s| Some((s.end[0]?.value(), s.end[1]?.value())));
    for corner in CORNERS {
        assert!(
            ends.any(|end| end == corner),
            "{label} no longer visits {corner:?} in order"
        );
    }
    let lines = emit_stream(tp.segments.iter().cloned().map(Ok), &EmitParams::default()).unwrap();
    assert!(
        !lines
            .iter()
            .any(|l| l.starts_with("G2 ") || l.starts_with("G3 ")),
        "{label} emitted an arc: {lines:?}"
    );
}

#[test]
fn a_square_survives_every_optimisation_pipeline() {
    let input = square();
    for (label, output) in [
        ("optimize_pipeline", optimize_pipeline(&input)),
        ("safe_pipeline", safe_pipeline(&input)),
        ("balanced_pipeline", balanced_pipeline(&input, None)),
        ("max_pipeline", max_pipeline(&input)),
        (
            "optimize_aggressive_pipeline",
            optimize_aggressive_pipeline(&input),
        ),
    ] {
        assert_still_a_square(label, &output);
    }
    // The geometry-only pipelines have nothing to merge here, so they must change nothing at all.
    assert_eq!(optimize_pipeline(&input), input);
    assert_eq!(safe_pipeline(&input), input);
}

#[test]
fn a_square_survives_every_gated_mode() {
    let input = square();
    for mode in [
        OptimizeMode::Safe,
        OptimizeMode::Balanced,
        OptimizeMode::Max,
    ] {
        let result = apply_gated(&input, &Contracts::default(), mode, None);
        assert!(result.accepted, "{mode:?}: {:?}", result.new_error_rules);
        assert_still_a_square(&format!("{mode:?}"), &result.toolpath);
    }
}

/// The refusal has to say what is off, why, and that KRL is a different emitter.
fn assert_rapid_refusal(route: &str, error: &str) {
    for expected in [
        "ABB RAPID output is disabled",
        "60 times too fast",
        "robot-krl",
    ] {
        assert!(error.contains(expected), "{route}: {error:?}");
    }
}

fn rapid_params() -> EmitParams {
    EmitParams {
        flavor: FirmwareFlavor::Rapid,
        ..EmitParams::default()
    }
}

#[test]
fn every_rapid_flavor_string_leads_to_a_refusal_not_to_another_dialect() {
    for name in ["rapid", "robot-rapid", "robotrapid", "RAPID"] {
        // The name still resolves. `Profile::emit_params` answers an unresolvable flavor with Marlin,
        // so rejecting it in the parser would turn a robot profile into printer g-code.
        let flavor = FirmwareFlavor::named(name).unwrap();
        assert_eq!(flavor, FirmwareFlavor::Rapid, "{name}");
        let params = EmitParams {
            flavor,
            ..EmitParams::default()
        };
        let error = emit_stream(square().segments.into_iter().map(Ok), &params).unwrap_err();
        assert_rapid_refusal(name, &error.to_string());

        let profile: Profile = serde_json::from_value(serde_json::json!({
            "version": 1,
            "firmware": { "flavor": name }
        }))
        .unwrap();
        let error = emit_stream(
            square().segments.into_iter().map(Ok),
            &profile.emit_params(),
        )
        .unwrap_err();
        assert_rapid_refusal("profile", &error.to_string());
    }
}

#[test]
fn rapid_writers_refuse_before_any_byte() {
    // The cnc_frame case used to be refused for its own reason; an empty program used to emit a module.
    let framed = EmitParams {
        cnc_frame: Some(CncFrame::default()),
        ..rapid_params()
    };
    for params in [rapid_params(), framed] {
        for segments in [square().segments, vec![]] {
            let mut written = Vec::new();
            let error =
                emit_stream_to_writer(segments.iter().cloned().map(Ok), &params, &mut written)
                    .unwrap_err();
            assert_rapid_refusal("emit_stream_to_writer", &error.to_string());
            assert!(written.is_empty());

            let error = dry_core::emit::emit_rapid_to_writer(
                segments.iter().cloned().map(Ok),
                &params,
                &mut written,
            )
            .unwrap_err();
            assert_rapid_refusal("emit_rapid_to_writer", &error.to_string());
            assert!(written.is_empty());
        }
    }
}

#[test]
fn the_remaining_core_routes_to_rapid_refuse() {
    let error = emit_gcode_chunks(&square(), &rapid_params(), 5).unwrap_err();
    assert_rapid_refusal("emit_gcode_chunks", &error.to_string());

    let error = DesignBuilder::new()
        .geometry(0.4, 0.2)
        .point(0.0, 0.0, 0.2)
        .point(10.0, 0.0, 0.2)
        .gcode(FirmwareFlavor::Rapid)
        .unwrap_err();
    assert_rapid_refusal("DesignBuilder::gcode", &error);

    let imported = import_gcode_with_map(
        "G1 X0 Y0 Z0.2 F1000\nG1 X1 Y0 Z0.2 E1\n",
        &GcodeImportParams::default(),
    )
    .unwrap();
    let spans: Vec<Toolpath> = imported
        .motion_spans()
        .into_iter()
        .map(|span| Toolpath {
            version: imported.toolpath.version,
            meta: None,
            segments: imported.toolpath.segments[span.segment_range()].to_vec(),
        })
        .collect();
    let error = imported
        .emit_source_preserving_spans(&spans, &rapid_params())
        .unwrap_err();
    assert_rapid_refusal("emit_source_preserving_spans", &error.to_string());
}

#[test]
fn both_lathe_generators_refuse_valid_and_invalid_parameters() {
    let invalid = LatheFacingParams {
        stock_diameter: -10.0,
        ..Default::default()
    };
    for result in [
        generate_lathe_facing_ops(&LatheFacingParams::default()),
        generate_lathe_facing_ops(&invalid),
        generate_lathe_od_turning_ops(&LatheTurningParams::default()),
    ] {
        let error = result.unwrap_err();
        for expected in ["disabled", "rapid", "#386"] {
            assert!(error.contains(expected), "{error}");
        }
    }
}

#[test]
fn every_pocket_generator_refuses_the_helical_entry_only() {
    let options = |helical: serde_json::Value| -> PocketOptions {
        serde_json::from_value(serde_json::json!({
            "shape": "circle", "cx": 0.0, "cy": 0.0, "radius": 20.0,
            "toolDiameter": 6.0, "depth": 4.0, "helicalEntry": helical,
        }))
        .unwrap()
    };
    let helical = options(true.into());
    for error in [
        try_pocket_ops(&helical).unwrap_err(),
        try_pocket_design(&helical).unwrap_err(),
        pocket_stepped_ops(&helical, 4.0, 1.0).unwrap_err(),
    ] {
        for expected in ["helical", "disabled", "wall", "#386"] {
            assert!(error.message.contains(expected), "{error}");
        }
    }
    let plain = try_pocket_ops(&options(false.into())).unwrap();
    assert!(!plain.is_empty());
    let unset = try_pocket_ops(&options(serde_json::Value::Null)).unwrap();
    assert_eq!(unset, plain);
}

/// `emit_stream` itself still renders these models: `proofs/` cites tests that emit through it.
#[test]
fn the_rotary_check_refuses_every_rotary_word_and_nothing_else() {
    use FirmwareFlavor::*;
    let check = |kinematics: &str, flavor, five_axis| {
        EmitParams {
            five_axis,
            kinematics: Kinematics::named(kinematics).unwrap(),
            flavor,
            ..EmitParams::default()
        }
        .check_rotary_output()
    };
    for (model, name) in [("bc", "B/C"), ("ac", "A/C"), ("ab", "A/B")] {
        for flavor in [
            Marlin, Klipper, Duet, Rs274, Grbl, Siemens, Heidenhain, Haas,
        ] {
            let error = check(model, flavor, true).unwrap_err();
            for expected in [name, "disabled", "wrong", "#386", "3-axis"] {
                assert!(error.contains(expected), "{flavor:?}: {error}");
            }
            assert!(!error.starts_with("error"), "{error}");
            assert!(check(model, flavor, false).is_ok());
        }
        for flavor in [RobotKrl, Irbcam, IrbcamCsv, Apt, Otp] {
            assert!(check(model, flavor, true).is_ok(), "{flavor:?}");
        }
    }
}

const MOVES: &str = "G0 X0 Y0 Z5\nG1 Z-1 F300\nG1 X20\n";

fn kind(source: &str, flavor: Option<FirmwareFlavor>) -> ProgramKind {
    import_gcode_with_map(source, &GcodeImportParams::default())
        .unwrap()
        .program_kind(flavor)
}

#[test]
fn a_cnc_program_is_known_by_its_commands_or_its_profile() {
    for command in [
        "S8000 M3",
        "M4 S100",
        "M05",
        "M13 S8000",
        "M14 S8000",
        "T1 M6",
        "M8",
        "G94",
        "G93",
        "G41 D1",
        "G43 H1",
        "G40",
        "G96 S200",
        "G81 X1 Y1 Z-2 R1 F100",
        // Behind a comment the line is read only in part.
        "M3 S8000 (SPINDLE ON)",
        "M0 (LOAD STOCK) M3 S8000",
    ] {
        let kind = kind(&format!("G21\n{command}\n{MOVES}"), None);
        assert!(
            matches!(&kind, ProgramKind::Cnc(why) if why.contains("line 2")),
            "{command}: {kind:?}"
        );
    }
    // What printer firmware has as well decides nothing, and neither does text.
    for line in [
        "G17",
        "G54",
        "G80",
        "G81",
        "G76",
        "G28",
        "M30",
        "M107",
        "M400",
        "; M3 S8000",
        "M117 M3 S8000",
        "M5.1",
    ] {
        let kind = kind(&format!("G21\n{line}\n{MOVES}"), None);
        assert!(matches!(kind, ProgramKind::Unclear(_)), "{line}: {kind:?}");
    }
    for flavor in [
        FirmwareFlavor::Rs274,
        FirmwareFlavor::Grbl,
        FirmwareFlavor::Haas,
    ] {
        assert!(matches!(kind(MOVES, Some(flavor)), ProgramKind::Cnc(_)));
    }
    // An extruder or a heater makes it a printer's, unless something else speaks for a mill.
    for line in ["M83", "M104 S200", "M190 S60", "G1 X30 E1"] {
        let source = format!("{line}\n{MOVES}");
        assert_eq!(kind(&source, None), ProgramKind::Printer, "{line}");
        for mixed in [
            kind(&format!("{source}M5\n"), None),
            kind(&source, Some(FirmwareFlavor::Rs274)),
        ] {
            assert!(
                matches!(mixed, ProgramKind::Unclear(_)),
                "{line}: {mixed:?}"
            );
        }
    }
    for flavor in [
        FirmwareFlavor::Marlin,
        FirmwareFlavor::Klipper,
        FirmwareFlavor::Duet,
    ] {
        // The profile alone is not enough: mills run such firmware too.
        let alone = kind(MOVES, Some(flavor));
        assert!(
            matches!(&alone, ProgramKind::Unclear(why) if why.contains("profile")),
            "{alone:?}"
        );
        for command in ["M3 S8000", "M5"] {
            let mixed = kind(&format!("{command}\n{MOVES}"), Some(flavor));
            assert!(
                matches!(mixed, ProgramKind::Unclear(_)),
                "{command}: {mixed:?}"
            );
        }
    }
}

/// `E` is a thread's lead or taper on `G32`, `G33` and `G76`. Haas uses `M83`, `M104` and `M109` for an
/// air jet, a probe arm and operator input, so beside a spindle start they say nothing.
#[test]
fn words_that_mills_use_too_are_not_printer_evidence() {
    for source in [
        "M3 S500\nG33 X20 Z-10 E1.5\n",
        "M3 S500\nG32 X20 Z-10 E1.5\nX19 Z-20 E1.5\nG0 X30\n",
        "M3 S500\nG76 P0.05 Z-10 I-0.1 J0.01 K0.05 E0.05\n",
        "M83\nM3 S500\n",
        "M3 S500\nM109 P501\n",
        "M13 S500\nM104\nM82\n",
    ] {
        let kind = kind(&format!("{source}{MOVES}"), None);
        assert!(matches!(kind, ProgramKind::Cnc(_)), "{source}: {kind:?}");
    }
    // An `E` word on any other line still counts beside a spindle.
    for source in [
        "M3 S500\nG1 X20 E1\n",
        "M3 S500\nG33 Z-10 E1.5\nG1 X20 E1\n",
        "M3 S500\nG92 E0\n",
    ] {
        let kind = kind(&format!("{source}{MOVES}"), None);
        assert!(
            matches!(kind, ProgramKind::Unclear(_)),
            "{source}: {kind:?}"
        );
    }
}

#[test]
fn an_unclear_program_is_warned_about_only_if_a_feed_move_would_be_raised() {
    let check = |source: &str| {
        import_gcode_with_map(source, &GcodeImportParams::default())
            .unwrap()
            .check_travel_lift(None)
            .unwrap()
    };
    let warning = check("G0 X0 Y0 Z5\nG1 Z-1 F300\nG1 X20\n").unwrap();
    assert!(warning.contains("cannot tell") && warning.contains("--mode safe"));
    assert_eq!(check("G0 X0 Y0 Z5\nG0 X20\n"), None);
}
