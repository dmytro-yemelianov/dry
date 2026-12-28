// These exercise the deprecated infallible `emit()` on purpose: it is still the entry point the
// in-tree call sites use, and refusing the whole program is part of what is under test here.
#![allow(deprecated)]

use super::emit_step_nc;
use super::gcode::num;

#[test]
fn number_format_matches_fullcontrol() {
    assert_eq!(num(1000.0), "1000");
    assert_eq!(num(0.2), "0.2");
    assert_eq!(num(0.0), "0");
    assert_eq!(num(0.498902), "0.498902");
    assert_eq!(num(10.0), "10");
    assert_eq!(num(-1.5), "-1.5");
}

#[test]
fn test_travel_g1_e0() {
    use super::{emit, EmitParams};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![Segment {
            start: [None, None, None],
            end: [Some(Length::mm(10.0)), None, None],
            travel: true,
            speed: Feedrate(1000.0),
            length: Length::mm(10.0),
            volume: Volume::ZERO,
            filament: Length::ZERO,
            width: None,
            height: None,
            kind: SegmentKind::Line,
            centre: None,
            clockwise: false,
            temperature: None,
            fan: None,
            flow: None,
            tool: None,
            power: None,
            at_feed: false,
            dwell_s: None,
            manual_gcode: None,
            orientation: None,
            control_points: None,
        }],
    };

    let gcode_default = emit(&tp, &EmitParams::default());
    assert_eq!(gcode_default[0], "G0 F1000 X10");

    let gcode_e0 = emit(
        &tp,
        &EmitParams {
            travel_g1_e0: true,
            ..EmitParams::default()
        },
    );
    assert_eq!(gcode_e0[0], "G1 F1000 X10 E0");

    let gcode_abs_e0 = emit(
        &tp,
        &EmitParams {
            relative_e: false,
            travel_g1_e0: true,
            ..EmitParams::default()
        },
    );
    assert_eq!(gcode_abs_e0[0], "G1 F1000 X10 E0");
}

#[test]
fn travel_arcs_emit_arc_commands_without_extrusion() {
    use super::{emit, EmitParams};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let base = Segment {
        start: [None, None, None],
        end: [
            Some(Length::mm(10.0)),
            Some(Length::mm(0.0)),
            Some(Length::mm(0.2)),
        ],
        travel: true,
        speed: Feedrate(8000.0),
        length: Length::mm(10.0),
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    };
    let arc = Segment {
        start: base.end,
        end: [
            Some(Length::mm(0.0)),
            Some(Length::mm(10.0)),
            Some(Length::mm(0.2)),
        ],
        kind: SegmentKind::Arc,
        centre: Some([Length::mm(0.0), Length::mm(0.0)]),
        length: Length::mm(std::f64::consts::FRAC_PI_2 * 10.0),
        ..base.clone()
    };
    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![base, arc],
    };

    let gcode = emit(&tp, &EmitParams::default());
    assert_eq!(gcode[1], "G3 X0 Y10 I-10 J0");
    assert!(!gcode[1].contains('E'));
}

#[test]
fn test_dwell_firmware_flavors() {
    use super::{emit, EmitParams, FirmwareFlavor};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let base = Segment {
        start: [None, None, None],
        end: [None, None, None],
        travel: true,
        speed: Feedrate(1000.0),
        length: Length::ZERO,
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Dwell,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: Some(1.5),
        manual_gcode: None,
        orientation: None,
        control_points: None,
    };
    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![base],
    };

    // Marlin/default uses G4 S1.5
    let gcode_marlin = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Marlin,
            ..EmitParams::default()
        },
    );
    assert_eq!(gcode_marlin[0], "G4 S1.5");

    // Duet uses G4 S1.5
    let gcode_duet = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Duet,
            ..EmitParams::default()
        },
    );
    assert_eq!(gcode_duet[0], "G4 S1.5");

    // Klipper uses G4 P1500
    let gcode_klipper = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Klipper,
            ..EmitParams::default()
        },
    );
    assert_eq!(gcode_klipper[0], "G4 P1500");

    // RS-274 uses the conservative Marlin-style dwell syntax (`G4 S<sec>`) for now.
    let gcode_rs274 = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Rs274,
            ..EmitParams::default()
        },
    );
    assert_eq!(gcode_rs274[0], "G4 S1.5");

    // GRBL uses `G4 P<sec>`.
    let gcode_grbl = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Grbl,
            ..EmitParams::default()
        },
    );
    assert_eq!(gcode_grbl[0], "G4 P1.5");

    // KRL is `WAIT SEC <s>`, inside the DEF/END module its renderer always writes. The bare
    // `WAIT 1.5` this used to assert is not KRL at all — the external grammar
    // (`tools/krl_check.sh`) rejects it with "no viable alternative at input 'WAIT1.5'".
    let krl = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::RobotKrl,
            ..EmitParams::default()
        },
    );
    assert_eq!(krl.first().map(String::as_str), Some("DEF dry ( )"));
    assert!(krl.iter().any(|l| l == "  WAIT SEC 1.5"), "{krl:?}");
    assert_eq!(krl.last().map(String::as_str), Some("END"));
}

#[test]
fn test_step_nc_emitter_is_deterministic() {
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![Segment {
            start: [None, None, None],
            end: [
                Some(Length::mm(10.0)),
                Some(Length::mm(0.0)),
                Some(Length::mm(0.0)),
            ],
            travel: true,
            speed: Feedrate(1200.0),
            length: Length::mm(10.0),
            volume: Volume::ZERO,
            filament: Length::ZERO,
            width: None,
            height: None,
            kind: SegmentKind::Line,
            centre: None,
            clockwise: false,
            temperature: None,
            fan: None,
            flow: None,
            tool: None,
            power: None,
            at_feed: false,
            dwell_s: None,
            manual_gcode: None,
            orientation: None,
            control_points: None,
        }],
    };

    let step_nc = emit_step_nc(
        &tp,
        &crate::emit::EmitParams {
            ..crate::emit::EmitParams::default()
        },
    )
    .expect("a finite toolpath is representable as STEP-NC");

    assert!(step_nc.contains("<stepnc"));
    assert!(step_nc.contains("<workingstep id=\"ws-0\""));
    assert!(step_nc.contains("<motion kind=\"line\""));
}

#[test]
fn test_step_nc_emitter_includes_five_axis_toolframe_intent() {
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![
            Segment {
                start: [None, None, None],
                end: [
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                    Some(Length::mm(0.2)),
                ],
                travel: true,
                speed: Feedrate(1200.0),
                length: Length::mm(10.0),
                volume: Volume::ZERO,
                filament: Length::ZERO,
                width: None,
                height: None,
                kind: SegmentKind::Line,
                centre: None,
                clockwise: false,
                temperature: None,
                fan: None,
                flow: None,
                tool: None,
                power: None,
                at_feed: false,
                dwell_s: None,
                manual_gcode: None,
                orientation: Some([0.0, 0.0, 1.0]),
                control_points: None,
            },
            Segment {
                start: [
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                    Some(Length::mm(0.2)),
                ],
                end: [
                    Some(Length::mm(20.0)),
                    Some(Length::mm(0.0)),
                    Some(Length::mm(0.4)),
                ],
                travel: false,
                speed: Feedrate(1200.0),
                length: Length::mm(10.0),
                volume: Volume::ZERO,
                filament: Length::ZERO,
                width: None,
                height: None,
                kind: SegmentKind::Line,
                centre: None,
                clockwise: false,
                temperature: None,
                fan: None,
                flow: None,
                tool: None,
                power: None,
                at_feed: false,
                dwell_s: None,
                manual_gcode: None,
                orientation: Some([1.0, 0.0, 0.0]),
                control_points: None,
            },
        ],
    };

    let step_nc = emit_step_nc(
        &tp,
        &crate::emit::EmitParams {
            ..crate::emit::EmitParams::default()
        },
    )
    .expect("a finite toolpath is representable as STEP-NC");

    let toolframes: Vec<&str> = step_nc
        .lines()
        .filter(|line| line.trim_start().starts_with("<toolframe"))
        .collect();
    assert_eq!(toolframes.len(), 2);
    assert!(toolframes[0].contains("i=\"0\""));
    assert!(toolframes[0].contains("j=\"0\""));
    assert!(toolframes[0].contains("k=\"1\""));
    assert!(toolframes[1].contains("i=\"1\""));
    assert!(toolframes[1].contains("j=\"0\""));
    assert!(toolframes[1].contains("k=\"0\""));
}

#[test]
fn test_rs274_output_is_parseable_and_importable() {
    use super::{emit, EmitParams, FirmwareFlavor};
    use crate::gcode::{import_gcode, parse_gcode_lines, GcodeImportParams};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let mut segments = Vec::new();
    let z = Some(Length::mm(0.0));
    let speed = Feedrate(1200.0);
    let length = Length::mm(20.0);

    segments.push(Segment {
        start: [None, None, None],
        end: [Some(Length::mm(20.0)), Some(Length::mm(0.0)), z],
        travel: false,
        speed,
        length,
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    });

    segments.push(Segment {
        start: [Some(Length::mm(20.0)), Some(Length::mm(0.0)), z],
        end: [Some(Length::mm(20.0)), Some(Length::mm(20.0)), z],
        travel: false,
        speed,
        length,
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    });

    segments.push(Segment {
        start: [Some(Length::mm(20.0)), Some(Length::mm(20.0)), z],
        end: [Some(Length::mm(0.0)), Some(Length::mm(20.0)), z],
        travel: false,
        speed,
        length,
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    });

    segments.push(Segment {
        start: [Some(Length::mm(0.0)), Some(Length::mm(20.0)), z],
        end: [Some(Length::mm(0.0)), Some(Length::mm(0.0)), z],
        travel: false,
        speed,
        length,
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    });

    segments.push(Segment {
        start: [Some(Length::mm(0.0)), Some(Length::mm(0.0)), z],
        end: [Some(Length::mm(0.0)), Some(Length::mm(0.0)), z],
        travel: true,
        speed,
        length: Length::ZERO,
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Dwell,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: Some(0.5),
        manual_gcode: None,
        orientation: None,
        control_points: None,
    });

    let tp = Toolpath {
        version: 0,
        meta: None,
        segments,
    };

    let gcode = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Rs274,
            relative_e: false,
            ..EmitParams::default()
        },
    )
    .join("\n");

    let parsed = parse_gcode_lines(&gcode).unwrap();
    let parsed_motion_count = parsed
        .iter()
        .filter(|line| matches!(line.record, crate::gcode::GcodeRecord::Motion(_)))
        .count();
    assert_eq!(
        parsed_motion_count, 5,
        "all emitted RS-274 lines should parse as motion records"
    );

    let imported = import_gcode(
        &gcode,
        &GcodeImportParams {
            relative_e: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(imported.segments.len(), 5);
    assert_eq!(imported.segments[4].kind, SegmentKind::Dwell);
}

#[test]
fn test_rs274_output_with_five_axis_is_parseable_and_importable() {
    use super::{emit, EmitParams, FirmwareFlavor, Kinematics};
    use crate::gcode::{import_gcode, parse_gcode_lines, GcodeImportParams};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![
            Segment {
                start: [None, None, None],
                end: [
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                    Some(Length::mm(0.0)),
                ],
                travel: false,
                speed: Feedrate(1200.0),
                length: Length::mm(10.0),
                volume: Volume::ZERO,
                filament: Length::ZERO,
                width: None,
                height: None,
                kind: SegmentKind::Line,
                centre: None,
                clockwise: false,
                temperature: None,
                fan: None,
                flow: None,
                tool: None,
                power: None,
                at_feed: false,
                dwell_s: None,
                manual_gcode: None,
                orientation: Some([1.0, 0.0, 0.0]),
                control_points: None,
            },
            Segment {
                start: [
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                    Some(Length::mm(0.0)),
                ],
                end: [
                    Some(Length::mm(10.0)),
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                ],
                travel: false,
                speed: Feedrate(1200.0),
                length: Length::mm(10.0),
                volume: Volume::ZERO,
                filament: Length::ZERO,
                width: None,
                height: None,
                kind: SegmentKind::Line,
                centre: None,
                clockwise: false,
                temperature: None,
                fan: None,
                flow: None,
                tool: None,
                power: None,
                at_feed: false,
                dwell_s: None,
                manual_gcode: None,
                orientation: Some([0.0, 1.0, 0.0]),
                control_points: None,
            },
        ],
    };

    let gcode = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Rs274,
            five_axis: true,
            kinematics: Kinematics::Bc {
                pivot_offset: [0.0, 0.0, 0.0],
                rotary_offset: [0.0, 0.0],
            },
            relative_e: false,
            ..EmitParams::default()
        },
    )
    .join("\n");

    let parsed = parse_gcode_lines(&gcode).unwrap();
    let parsed_motion_count = parsed
        .iter()
        .filter(|line| matches!(line.record, crate::gcode::GcodeRecord::Motion(_)))
        .count();
    assert_eq!(
        parsed_motion_count, 2,
        "all emitted RS-274 5-axis lines should parse"
    );

    assert!(gcode.contains("B90"));
    assert!(gcode.contains("C90"));

    // The program carries B/C words, so import needs the model they were posted for. Before the
    // orientation round-trip landed, these two tests passed while the importer silently discarded
    // every rotary word: the name said "importable" and the behaviour dropped the orientation.
    let imported = import_gcode(
        &gcode,
        &GcodeImportParams {
            relative_e: false,
            kinematics: Some(Kinematics::Bc {
                pivot_offset: [0.0, 0.0, 0.0],
                rotary_offset: [0.0, 0.0],
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(imported.segments.len(), 2);
    assert_eq!(imported.segments[1].kind, SegmentKind::Line);
}

#[test]
fn robot_krl_output_is_a_kuka_module_and_is_no_longer_g_code_dry_can_import() {
    use super::{emit, EmitParams, FirmwareFlavor, Kinematics};
    use crate::gcode::parse_gcode_lines;
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    // This test used to be `test_robot_krl_output_with_five_axis_is_parseable_and_importable`, and
    // what it proved was that Dry's own g-code parser could read Dry's own g-code-shaped KRL —
    // which is circular, and was only ever possible because the output was not KRL. Real KRL is a
    // `DEF`/`END` module of `{E6POS: ...}` aggregates. The g-code importer cannot read that, and
    // this test now pins that fact so nobody restores a round-trip by regressing the emitter.
    // What replaces the round-trip as evidence: `crates/core/tests/krl_program_structure.rs` for
    // the structure, and `tools/krl_check.sh` — an external grammar nobody here wrote — for the
    // syntax. Neither is a controller.
    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![Segment {
            start: [None, None, None],
            end: [
                Some(Length::mm(10.0)),
                Some(Length::mm(0.0)),
                Some(Length::mm(0.0)),
            ],
            travel: false,
            speed: Feedrate(1200.0),
            length: Length::mm(10.0),
            volume: Volume::ZERO,
            filament: Length::ZERO,
            width: None,
            height: None,
            kind: SegmentKind::Line,
            centre: None,
            clockwise: false,
            temperature: None,
            fan: None,
            flow: None,
            tool: None,
            at_feed: false,
            dwell_s: None,
            manual_gcode: None,
            orientation: Some([1.0, 0.0, 0.0]),
            control_points: None,
            power: None,
        }],
    };

    let program = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::RobotKrl,
            five_axis: true,
            kinematics: Kinematics::Bc {
                pivot_offset: [0.0, 0.0, 0.0],
                rotary_offset: [0.0, 0.0],
            },
            ..EmitParams::default()
        },
    )
    .join("\n");

    // The tool axis lies in the XY plane along +X: A = atan2(0, 1) = 0, B = acos(0) = 90.
    assert!(
        program.contains("  LIN {E6POS: X 10.0, Y 0.0, Z 0.0, A 0.0, B 90.0, C 180.0}"),
        "{program}"
    );

    // And the g-code parser refuses it outright rather than lifting anything: `DEF` scans as a `D`
    // word with the value `EF`. A KRL module is not g-code, and the failure is loud.
    let err = parse_gcode_lines(&program).expect_err(
        "a KRL module must not parse as g-code; if it does the emitter has regressed to word \
         substitution",
    );
    assert!(format!("{err}").contains("bad D word"), "{err}");
}

#[test]
fn test_rs274_arc_output_is_parseable_and_importable() {
    use super::{emit, EmitParams, FirmwareFlavor};
    use crate::gcode::{import_gcode, parse_gcode_lines, GcodeImportParams};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![
            Segment {
                start: [None, None, None],
                end: [
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                    Some(Length::mm(0.0)),
                ],
                travel: true,
                speed: Feedrate(900.0),
                length: Length::mm(10.0),
                volume: Volume::ZERO,
                filament: Length::ZERO,
                width: None,
                height: None,
                kind: SegmentKind::Line,
                centre: None,
                clockwise: false,
                temperature: None,
                fan: None,
                flow: None,
                tool: None,
                power: None,
                at_feed: false,
                dwell_s: None,
                manual_gcode: None,
                orientation: None,
                control_points: None,
            },
            Segment {
                start: [
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                    Some(Length::mm(0.0)),
                ],
                end: [
                    Some(Length::mm(0.0)),
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                ],
                travel: false,
                speed: Feedrate(900.0),
                length: Length::mm(std::f64::consts::PI * 5.0 * 0.5),
                volume: Volume::ZERO,
                filament: Length::ZERO,
                width: None,
                height: None,
                kind: SegmentKind::Arc,
                centre: Some([Length::mm(5.0), Length::mm(5.0)]),
                clockwise: true,
                temperature: None,
                fan: None,
                flow: None,
                tool: None,
                power: None,
                at_feed: false,
                dwell_s: None,
                manual_gcode: None,
                orientation: None,
                control_points: None,
            },
            Segment {
                start: [
                    Some(Length::mm(0.0)),
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                ],
                end: [
                    Some(Length::mm(0.0)),
                    Some(Length::mm(10.0)),
                    Some(Length::mm(0.0)),
                ],
                travel: true,
                speed: Feedrate(900.0),
                length: Length::ZERO,
                volume: Volume::ZERO,
                filament: Length::ZERO,
                width: None,
                height: None,
                kind: SegmentKind::Dwell,
                centre: None,
                clockwise: false,
                temperature: None,
                fan: None,
                flow: None,
                tool: None,
                power: None,
                at_feed: false,
                dwell_s: Some(0.75),
                manual_gcode: None,
                orientation: None,
                control_points: None,
            },
        ],
    };

    let gcode = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Rs274,
            relative_e: false,
            ..EmitParams::default()
        },
    )
    .join("\n");

    let parsed = parse_gcode_lines(&gcode).unwrap();
    let motion_count = parsed
        .iter()
        .filter(|line| matches!(line.record, crate::gcode::GcodeRecord::Motion(_)))
        .count();
    assert_eq!(
        motion_count, 3,
        "RS-274 travel, arc and dwell should produce three motion records"
    );

    let imported = import_gcode(
        &gcode,
        &GcodeImportParams {
            relative_e: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(imported.segments.len(), 3);
    assert_eq!(imported.segments[1].kind, SegmentKind::Arc);
    assert_eq!(imported.segments[2].kind, SegmentKind::Dwell);
}

#[test]
fn non_extruder_flavors_emit_no_e_words() {
    use super::{emit, EmitParams, FirmwareFlavor};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    // An extruding move: on an FFF target this carries an E word.
    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![Segment {
            start: [None, None, None],
            end: [Some(Length::mm(10.0)), None, None],
            travel: false,
            speed: Feedrate(1000.0),
            length: Length::mm(10.0),
            volume: Volume::ZERO,
            filament: Length::mm(0.5),
            width: None,
            height: None,
            kind: SegmentKind::Line,
            centre: None,
            clockwise: false,
            temperature: None,
            fan: None,
            flow: None,
            tool: None,
            power: None,
            at_feed: false,
            dwell_s: None,
            manual_gcode: None,
            orientation: None,
            control_points: None,
        }],
    };

    // FFF targets keep the extruder word.
    let marlin = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Marlin,
            ..EmitParams::default()
        },
    );
    assert!(
        marlin.iter().any(|l| l.contains('E')),
        "marlin must keep the extruder word: {marlin:?}"
    );

    // RS-274 and GRBL controllers have no E axis; an E word is a program error there.
    for flavor in [FirmwareFlavor::Rs274, FirmwareFlavor::Grbl] {
        let gcode = emit(
            &tp,
            &EmitParams {
                flavor,
                ..EmitParams::default()
            },
        );
        for line in &gcode {
            assert!(
                !line.contains('E'),
                "{flavor:?} must not emit an extruder word: {line}"
            );
        }
        assert!(
            gcode.iter().any(|l| l.starts_with("G1")),
            "{flavor:?} must still emit the cutting move: {gcode:?}"
        );
    }
}

#[test]
fn non_extruder_flavors_keep_travel_and_cut_moves_distinct() {
    use super::{emit, EmitParams, FirmwareFlavor};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let seg = |travel: bool, filament: f64, x: f64| Segment {
        start: [None, None, None],
        end: [Some(Length::mm(x)), None, None],
        travel,
        speed: Feedrate(1000.0),
        length: Length::mm(10.0),
        volume: Volume::ZERO,
        filament: Length::mm(filament),
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    };
    let tp = Toolpath {
        version: 0,
        meta: None,
        segments: vec![seg(true, 0.0, 10.0), seg(false, 0.5, 20.0)],
    };

    // Suppressing E must not collapse a cutting move into a rapid.
    let gcode = emit(
        &tp,
        &EmitParams {
            flavor: FirmwareFlavor::Rs274,
            ..EmitParams::default()
        },
    );
    assert!(
        gcode.iter().any(|l| l.starts_with("G0")),
        "travel must stay a rapid: {gcode:?}"
    );
    assert!(
        gcode.iter().any(|l| l.starts_with("G1")),
        "the extruding/cutting move must stay a feed move, not a rapid: {gcode:?}"
    );
}

#[test]
fn five_axis_arc_offsets_do_not_depend_on_the_preceding_orientation() {
    use super::{emit, EmitParams, Kinematics};
    use crate::ir::{Segment, SegmentKind, Toolpath};
    use crate::units::{Feedrate, Length, Volume};

    let tilted = Some([0.0, 0.6, 0.8]);
    let other = Some([0.6, 0.0, 0.8]);

    let lead_in = |orientation| Segment {
        start: [None, None, None],
        end: [
            Some(Length::mm(10.0)),
            Some(Length::mm(0.0)),
            Some(Length::mm(0.2)),
        ],
        travel: true,
        speed: Feedrate(1000.0),
        length: Length::mm(10.0),
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power: None,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation,
        control_points: None,
    };
    // The same quarter arc in both programs: same start, end, centre and orientation.
    let arc = Segment {
        end: [
            Some(Length::mm(0.0)),
            Some(Length::mm(10.0)),
            Some(Length::mm(0.2)),
        ],
        kind: SegmentKind::Arc,
        centre: Some([Length::mm(0.0), Length::mm(0.0)]),
        length: Length::mm(std::f64::consts::FRAC_PI_2 * 10.0),
        orientation: tilted,
        ..lead_in(tilted)
    };

    let params = EmitParams {
        five_axis: true,
        kinematics: Kinematics::Bc {
            pivot_offset: [0.0, 0.0, 0.0],
            rotary_offset: [0.0, 0.0],
        },
        ..EmitParams::default()
    };
    let arc_line = |lead_orientation| {
        let tp = Toolpath {
            version: 0,
            meta: None,
            segments: vec![lead_in(lead_orientation), arc.clone()],
        };
        let gcode = emit(&tp, &params);
        gcode
            .iter()
            .find(|l| l.starts_with("G2") || l.starts_with("G3"))
            .expect("expected an arc line")
            .clone()
    };

    // I/J are an incremental start→centre offset: both endpoints must be expressed in the arc's
    // own table frame, so the offset cannot depend on what the tool was oriented to beforehand.
    let same = arc_line(tilted);
    let changed = arc_line(other);
    let ij = |line: &str| {
        line.split_whitespace()
            .filter(|t| t.starts_with('I') || t.starts_with('J'))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ij(&same),
        ij(&changed),
        "arc I/J must not change with the preceding orientation:\n  after same:    {same}\n  after changed: {changed}"
    );
}

fn power_seg(x: f64, power: Option<f64>) -> crate::ir::Segment {
    use crate::ir::{Segment, SegmentKind};
    use crate::units::{Feedrate, Length, Volume};
    Segment {
        start: [None, None, None],
        end: [Some(Length::mm(x)), None, None],
        travel: false,
        speed: Feedrate(1000.0),
        length: Length::mm(10.0),
        volume: Volume::ZERO,
        filament: Length::ZERO,
        width: None,
        height: None,
        kind: SegmentKind::Line,
        centre: None,
        clockwise: false,
        temperature: None,
        fan: None,
        flow: None,
        tool: None,
        power,
        at_feed: false,
        dwell_s: None,
        manual_gcode: None,
        orientation: None,
        control_points: None,
    }
}

/// The power channel under GRBL: `S` is modal like `F`, `M3` is written once on the first nonzero
/// level, a return to zero is spelt `M5`, and a program never ends with the beam still live.
#[test]
fn grbl_power_channel_emits_modal_s_with_m3_and_m5() {
    use super::{emit_stream, EmitParams, FirmwareFlavor};

    let grbl = EmitParams {
        flavor: FirmwareFlavor::Grbl,
        ..EmitParams::default()
    };

    // A commanded off is spelt out even before anything of ours is on: `Some(0.0)` and `None` are
    // different IR states, and the difference has to survive into the g-code — the controller may be
    // live from a previous program.
    let lines = emit_stream(
        [
            power_seg(1.0, Some(0.0)),
            power_seg(2.0, Some(600.0)),
            power_seg(3.0, Some(600.0)), // unchanged ⇒ no word, exactly like a held feedrate
            power_seg(4.0, Some(300.0)),
            power_seg(5.0, Some(0.0)),
            power_seg(6.0, Some(400.0)),
        ]
        .map(Ok),
        &grbl,
    )
    .expect("grbl power program emits");
    assert_eq!(
        lines,
        vec![
            "M5",
            "G1 F1000 X1",
            "S600 M3",
            "G1 X2",
            "G1 X3",
            "S300",
            "G1 X4",
            "M5",
            "G1 X5",
            "S400 M3",
            "G1 X6",
            // the program ends with the beam on ⇒ the emitter turns it off.
            "M5",
        ]
    );

    // An unset channel is "not commanded": it neither starts nor stops the spindle.
    let untouched = emit_stream([power_seg(1.0, None), power_seg(2.0, None)].map(Ok), &grbl)
        .expect("power-free grbl program emits");
    assert_eq!(untouched, vec!["G1 F1000 X1", "G1 X2"]);
}

/// The channel reaches metal only through GRBL. RS-274 commands the spindle once per program through
/// `CncFrame`; the printer flavors have no spindle at all. A flavor that cannot render a commanded
/// power **refuses** the program — dropping it silently is the vacuous emission ADR 0002 §4 forbids,
/// and on RS-274 it would mean cutting at the frame's RPM instead of the commanded one.
#[test]
fn non_grbl_flavors_refuse_the_power_channel() {
    use super::{emit_stream, EmitParams, FirmwareFlavor};

    for flavor in [
        FirmwareFlavor::Marlin,
        FirmwareFlavor::Klipper,
        FirmwareFlavor::Duet,
        FirmwareFlavor::Rs274,
        FirmwareFlavor::RobotKrl,
    ] {
        let params = EmitParams {
            flavor,
            ..EmitParams::default()
        };
        match emit_stream([power_seg(10.0, Some(600.0))].map(Ok), &params) {
            Ok(lines) => panic!("{flavor:?} silently dropped the power channel: {lines:?}"),
            Err(error) => {
                let text = error.to_string();
                assert!(
                    text.contains("power channel") && text.contains("S600"),
                    "the refusal must name the channel and the level, got: {text}"
                );
            }
        }
        // An *unset* channel is not a commanded state: those flavors still emit exactly as before.
        let lines = emit_stream([power_seg(10.0, None)].map(Ok), &params).expect("emits");
        for line in &lines {
            // Token-based, not substring: a spindle command is the *word* `M3`/`M5` or `S<number>`.
            // A substring test fails on any prose or identifier containing those letters — KRL's
            // banner, and `$BASE`/`E6POS` in its module header — none of which commands a spindle.
            let commands_spindle = line.split_whitespace().any(|word| {
                word == "M3"
                    || word == "M5"
                    || word
                        .strip_prefix('S')
                        .is_some_and(|rest| rest.parse::<f64>().is_ok())
            });
            assert!(
                !commands_spindle,
                "{flavor:?} must not render the power channel: {line}"
            );
        }
    }
}

/// The RS-274 refusal points at the one place that *does* command its spindle, so the conflict rule
/// (`docs/11` §1) is discoverable from the diagnostic and not only from the docs.
#[test]
fn rs274_power_refusal_names_the_program_frame() {
    use super::{emit_stream, EmitParams, FirmwareFlavor};

    let error = emit_stream(
        [power_seg(10.0, Some(600.0))].map(Ok),
        &EmitParams {
            flavor: FirmwareFlavor::Rs274,
            ..EmitParams::default()
        },
    )
    .expect_err("rs274 refuses a per-segment power");
    let text = error.to_string();
    assert!(
        text.contains("machine.cnc") && text.contains("spindle_rpm"),
        "the RS-274 refusal must name the program frame, got: {text}"
    );
}

/// ADR 0002 §4: emit is the last gate before metal, so an unrepresentable power refuses the program
/// rather than writing `SNaN` or a negative `S` a controller will read as something else.
///
/// The domain check runs on **every** flavor, not just the one that renders the channel: an IR file
/// can carry a negative `power` (the L1 `validate_design` guard is not on that path), and a refusal
/// that only fires under GRBL would let it through everywhere else.
#[test]
fn every_flavor_refuses_non_finite_and_negative_power() {
    use super::{emit_stream, EmitParams, FirmwareFlavor};

    for flavor in [
        FirmwareFlavor::Grbl,
        FirmwareFlavor::Marlin,
        FirmwareFlavor::Klipper,
        FirmwareFlavor::Duet,
        FirmwareFlavor::Rs274,
        FirmwareFlavor::RobotKrl,
    ] {
        let params = EmitParams {
            flavor,
            ..EmitParams::default()
        };
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            match emit_stream([power_seg(10.0, Some(bad))].map(Ok), &params) {
                Ok(lines) => panic!("{flavor:?} accepted power {bad}: {lines:?}"),
                Err(error) => {
                    let text = error.to_string();
                    assert!(
                        text.contains("finite and >= 0"),
                        "the refusal must name the domain, got: {text}"
                    );
                }
            }
        }
    }
}
