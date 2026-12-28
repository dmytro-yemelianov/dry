//! Containment: two outputs that were unsafe are switched off until they are properly fixed, and these
//! tests hold them off.
//!
//! * **Arc fitting.** `arc_fit` checks only the vertices of a run against the fitted circle, never how
//!   far each chord lies from the arc that replaces it. The four corners of a square lie on one circle,
//!   so four `G1` sides became one full-circle `G3`. No optimisation pipeline may run it.
//! * **ABB RAPID.** The emitter writes mm/min as mm/s `speeddata`, defaults to a tool-up pose and drops
//!   splines and manual g-code. Every public route to it must refuse before a byte is written.

use dry_core::sdk::DesignBuilder;
use dry_core::{
    apply_gated, balanced_pipeline, emit_gcode_chunks, emit_stream, emit_stream_to_writer,
    import_gcode_with_map, max_pipeline, optimize_aggressive_pipeline, optimize_pipeline, resolve,
    safe_pipeline, CncFrame, Contracts, Design, EmitParams, FirmwareFlavor, GcodeImportParams,
    OptimizeMode, Profile, ResolveParams, SegmentKind, Toolpath,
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
