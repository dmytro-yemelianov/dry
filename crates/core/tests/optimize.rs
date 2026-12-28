//! P2.x — L2 optimisation passes (semantics-preserving IR→IR transforms). `merge_collinear` coalesces
//! consecutive collinear moves that share all process state into one longer move: fewer segments, the
//! *same* path and the *same* deposited material. This is the clearest demonstration of the compiler
//! thesis — a pass that rewrites the IR while preserving its meaning.

use dry_core::{
    import_gcode, merge_collinear, resolve, simulate, Design, GcodeImportParams, ResolveParams,
};

fn design(ops: &str) -> Design {
    serde_json::from_str(&format!("{{\"ops\":{ops}}}")).unwrap()
}

fn straight_run() -> Design {
    // three collinear points along +X — the middle one is redundant.
    design(
        r#"[{"op":"geometry","width":0.6,"height":0.2},{"op":"extruder","on":true},
            {"op":"move","x":0,"y":0,"z":0.2},{"op":"move","x":5,"y":0,"z":0.2},
            {"op":"move","x":10,"y":0,"z":0.2}]"#,
    )
}

#[test]
fn collinear_moves_merge_into_one() {
    let tp = resolve(&straight_run(), &ResolveParams::default());
    let opt = merge_collinear(&tp);
    // the two length-5 collinear moves become one length-10 move.
    assert!(opt.segments.len() < tp.segments.len());
    let merged = opt
        .segments
        .iter()
        .find(|s| s.length.value() > 1.0)
        .unwrap();
    assert_eq!(merged.end, tp.segments.last().unwrap().end);
    assert!((merged.length.value() - 10.0).abs() < 1e-12);
}

#[test]
fn merge_preserves_simulation_metrics() {
    let tp = resolve(&straight_run(), &ResolveParams::default());
    let opt = merge_collinear(&tp);
    let (a, b) = (simulate(&tp), simulate(&opt));
    assert!((a.total_time_s.value() - b.total_time_s.value()).abs() < 1e-12);
    assert!((a.extruded_volume.value() - b.extruded_volume.value()).abs() < 1e-12);
    assert!((a.extruding_distance.value() - b.extruding_distance.value()).abs() < 1e-12);
    assert!((a.max_flow_rate.value() - b.max_flow_rate.value()).abs() < 1e-12);
    // the whole point: fewer counted moves.
    assert!(b.segment_count < a.segment_count);
}

#[test]
fn direction_changes_are_not_merged() {
    // a square: every corner turns 90°, so nothing collinear merges.
    let tp = resolve(
        &design(
            r#"[{"op":"geometry","width":0.6,"height":0.2},{"op":"extruder","on":true},
                {"op":"move","x":0,"y":0,"z":0.2},{"op":"move","x":10,"y":0,"z":0.2},
                {"op":"move","x":10,"y":10,"z":0.2},{"op":"move","x":0,"y":10,"z":0.2},
                {"op":"move","x":0,"y":0,"z":0.2}]"#,
        ),
        &ResolveParams::default(),
    );
    assert_eq!(merge_collinear(&tp).segments.len(), tp.segments.len());
}

#[test]
fn differing_state_breaks_the_run() {
    // a speed change between two otherwise-collinear moves prevents the merge.
    let tp = resolve(
        &design(
            r#"[{"op":"geometry","width":0.6,"height":0.2},{"op":"extruder","on":true},
                {"op":"move","x":0,"y":0,"z":0.2},{"op":"move","x":5,"y":0,"z":0.2},
                {"op":"speed","print":2000},{"op":"move","x":10,"y":0,"z":0.2}]"#,
        ),
        &ResolveParams::default(),
    );
    assert_eq!(merge_collinear(&tp).segments.len(), tp.segments.len());
}

#[test]
fn merge_is_idempotent() {
    let tp = resolve(&straight_run(), &ResolveParams::default());
    let once = merge_collinear(&tp);
    let twice = merge_collinear(&once);
    assert_eq!(once, twice);
}

/// The filament of each move after merging a run along X, given as `(end, filament)`.
fn merged(run: &[(f64, f64)]) -> Vec<f64> {
    let mut source = "M83\nG1 X0 Y0 Z1 F600\n".to_string();
    for (x, e) in run {
        source += &format!("G1 X{x} E{e}\n");
    }
    let tp = import_gcode(&source, &GcodeImportParams::default()).unwrap();
    let opt = merge_collinear(&tp);
    opt.segments[1..]
        .iter()
        .map(|s| s.filament.value())
        .collect()
}

#[test]
fn only_equal_filament_per_millimetre_is_merged() {
    // the same bead, extruded or taken back, or none at all
    assert_eq!(merged(&[(5.0, 0.5), (15.0, 1.0)]), [1.5]);
    assert_eq!(merged(&[(5.0, -0.5), (15.0, -1.0)]), [-1.5]);
    assert_eq!(merged(&[(5.0, 0.0), (15.0, 0.0)]), [0.0]);
    for other in [
        [(10.0, 1.0), (12.0, -0.4)],
        [(10.0, 1.0), (20.0, 0.2)],
        [(10.0, 1.0), (12.0, 0.0)],
        [(10.0, 0.0), (12.0, 0.2)],
        [(10.0, 0.0), (12.0, -0.2)],
        [(10.0, -1.0), (20.0, -0.2)],
        // too little filament for rounding to rule out, but of opposite signs
        [(0.01, 0.00001), (0.02, -0.00001)],
        [(0.01, 0.00001), (0.02, 0.0)],
    ] {
        assert_eq!(merged(&other), [other[0].1, other[1].1], "{other:?}");
    }
}

#[test]
fn rounding_in_the_file_does_not_split_a_bead() {
    // 0.03326 mm/mm over 0.123, 0.050 and 1.207 mm, with `E` to five decimals
    let run = [(0.123, 0.00409), (0.173, 0.00166), (1.38, 0.04014)];
    assert_eq!(merged(&run).len(), 1);
    // The allowance is for rounding only, however short the moves are.
    assert_eq!(merged(&[(0.1, 0.0033), (0.2, 0.0036)]).len(), 2);
}

/// Each step is within rounding of the one before, but the last bead is a third thicker than the first.
#[test]
fn a_slowly_changing_bead_is_not_averaged() {
    let run: Vec<(f64, f64)> = (0..=300)
        .map(|k| (f64::from(k + 1), 0.03 + 0.00003 * f64::from(k)))
        .collect();
    let mut source = "M83\nG1 X0 Y0 Z1 F600\n".to_string();
    for (x, e) in &run {
        source += &format!("G1 X{x} E{e:.5}\n");
    }
    let opt = merge_collinear(&import_gcode(&source, &GcodeImportParams::default()).unwrap());
    assert!(opt.segments.len() < 200, "{}", opt.segments.len());
    for (x, e) in run {
        let covering = opt
            .segments
            .iter()
            .find(|s| s.end[0].unwrap().value() >= x)
            .unwrap();
        let rate = covering.filament.value() / covering.length.value();
        assert!(
            (rate - e).abs() <= 1e-5 + 1e-3 * rate + 1e-12,
            "{x}: {rate}, not {e}"
        );
    }
}
