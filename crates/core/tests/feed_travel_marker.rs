//! `Segment::at_feed`: carried by every codec and pass, or refused, never dropped.

use dry_core::codec::{decode, encode, encode_chunked};
use dry_core::emit::{
    emit_grbl_laser, emit_plasma_waterjet, CuttingParams, LaserError, LaserParams,
};
use dry_core::{
    apply_gated, decode_dry2, encode_dry2, export_3mf_xml, import_3mf_xml, import_gcode, reverse,
    Contracts, DexelGrid, GcodeImportParams, OptimizeMode, Toolpath,
};

const MILL: &str = "G21 G90 G17\nG0 X0 Y0 Z5\nG1 Z-2 F100\nG1 X50 F400\nG0 Z5\n";

fn mill() -> Toolpath {
    let tp = import_gcode(MILL, &GcodeImportParams::default()).unwrap();
    assert_eq!(marks(&tp), [false, true, true, false]);
    tp
}

fn marks(tp: &Toolpath) -> Vec<bool> {
    assert!(tp.segments.iter().all(|s| s.travel));
    tp.segments.iter().map(|s| s.at_feed).collect()
}

fn unmarked() -> Toolpath {
    let mut tp = mill();
    tp.segments.iter_mut().for_each(|s| s.at_feed = false);
    tp
}

#[test]
fn lossless_codecs_round_trip_the_marker() {
    let tp = mill();
    assert_eq!(Toolpath::from_json(&tp.to_json()).unwrap(), tp);
    assert_eq!(decode(&encode(&tp)).unwrap(), tp);
    assert_eq!(decode(&encode_chunked(&tp)).unwrap(), tp);
}

#[test]
fn a_toolpath_without_the_marker_keeps_its_encoding() {
    let tp = unmarked();
    assert!(!tp.to_json().contains("at_feed"));
    assert_eq!(encode(&tp)[4], 1);
    // DRY2: magic, version, count, then row flags in which only the travel bit is set.
    assert_ne!(encode_dry2(&tp), encode_dry2(&mill()));
    assert_eq!(decode_dry2(&encode_dry2(&tp)).unwrap().segments.len(), 4);
    assert!(!export_3mf_xml(&tp).unwrap().contains("at_feed"));
}

#[test]
fn a_reader_without_the_marker_refuses_the_binary_forms() {
    // It accepts DRY0 up to enc_ver 2. The DRY1 bit is outside the mask 0xFFFFF it checks.
    assert_eq!(encode(&mill())[4], 4);
    let mut unknown = encode(&mill());
    unknown[4] = 3;
    assert!(decode(&unknown).is_err(), "3 is reserved, not a synonym");
}

#[test]
fn lossy_and_xml_forms_keep_the_marker() {
    assert_eq!(
        marks(&decode_dry2(&encode_dry2(&mill())).unwrap()),
        marks(&mill())
    );
    assert_eq!(
        marks(&import_3mf_xml(&export_3mf_xml(&mill()).unwrap()).unwrap()),
        marks(&mill())
    );
}

/// A reader that ignores `at_feed` must see a feed move, not a rapid.
#[test]
fn an_older_3mf_reader_does_not_see_a_rapid() {
    let xml = export_3mf_xml(&mill()).unwrap();
    let old = import_3mf_xml(&xml.replace(" at_feed=\"true\"", "")).unwrap();
    let travel: Vec<bool> = old.segments.iter().map(|s| s.travel).collect();
    assert_eq!(travel, [true, false, false, true]);
}

#[test]
fn no_optimisation_mode_turns_a_marked_move_into_a_rapid() {
    let source = "G1 X0 Y0 Z1 F6000\nM83\nG1 X10 E1 F1200\nG1 X50 F6000\nG1 X60 E1 F1200\n\
                  G1 X20 F6000\nG1 X30 E1 F1200\n";
    let tp = import_gcode(source, &GcodeImportParams::default()).unwrap();
    for mode in [
        OptimizeMode::Safe,
        OptimizeMode::Balanced,
        OptimizeMode::Max,
    ] {
        let out = apply_gated(&tp, &Contracts::default(), mode, None).toolpath;
        assert!(out.segments.iter().any(|s| s.travel));
        assert!(!out.segments.iter().any(|s| s.is_rapid()), "{mode:?}");
    }
}

#[test]
fn an_imported_cut_removes_stock() {
    let mut grid = DexelGrid::new_stock(0.0, -5.0, -5.0, 50.0, 5.0, 0.0, 0.5).unwrap();
    grid.simulate_toolpath(&mill(), 2.0, false).unwrap();
    assert!(grid.remaining_volume() < grid.initial_volume() - 100.0);
}

#[test]
fn outputs_that_cannot_state_it_refuse() {
    let params = CuttingParams::default();
    assert!(emit_plasma_waterjet(&mill(), &params).is_err());
    assert!(emit_plasma_waterjet(&unmarked(), &params).is_ok());
    let mut laser = mill();
    laser
        .segments
        .iter_mut()
        .for_each(|s| s.power = Some(100.0));
    assert_eq!(
        emit_grbl_laser(&laser, &LaserParams::default()),
        Err(LaserError::UnknownBeam { segment: 1 })
    );
    assert!(reverse(&mill()).is_err());
    assert!(reverse(&unmarked()).is_ok());
}
