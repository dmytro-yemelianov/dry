//! ABB RAPID Robot Program Emission — **disabled**.
//!
//! [`emit_rapid_to_writer`] refuses every program, and [`super::emit_stream_to_writer`] refuses the
//! flavor before reading a segment. The renderer below is kept, tested and unreachable from outside
//! this module until it is fixed. What is wrong with it:
//!
//! - `speeddata` is in mm/s but is written from the IR's mm/min feedrate, 60 times too fast;
//! - a segment without an orientation gets a tool-up pose (`[1, 0, 0, 0]`);
//! - splines and manual g-code are dropped without an error.
//!
//! The rest of this header describes the renderer.
//!
//! Generates modular, standard ABB RAPID code (`.mod`) with robtarget positions,
//! quaternion orientations `[q1, q2, q3, q4]`, speeddata, zonedata,
//! and MoveL / MoveC instructions.
//!
//! For `MoveC`, ABB defines the first robtarget as `CirPoint`: a point on the circular path,
//! not the circle centre. Dry derives that point from the IR centre and direction. The emitter
//! performs exact representability checks here; tolerance-bearing radius validation remains the
//! verifier/resolver's responsibility and must run before emission.

use super::kinematics::unit_orientation;
use super::EmitParams;
use crate::codec::CodecError;
use crate::ir::{Segment, SegmentKind};
use std::io::Write;

/// Convert a 3D unit direction vector to a quaternion [w, x, y, z] (representing rotation from \[0,0,1\]).
pub fn quaternion_from_direction(dir: [f64; 3]) -> [f64; 4] {
    let [dx, dy, dz] = dir;
    if dz > 0.999999 {
        [1.0, 0.0, 0.0, 0.0]
    } else if dz < -0.999999 {
        [0.0, 1.0, 0.0, 0.0]
    } else {
        let w = 1.0 + dz;
        let x = -dy;
        let y = dx;
        let z = 0.0;
        let norm = (w * w + x * x + y * y + z * z).sqrt();
        [w / norm, x / norm, y / norm, z / norm]
            .map(|component| if component == 0.0 { 0.0 } else { component })
    }
}

/// The signed angle swept from `start` to `end` about an arc centre, in radians.
fn signed_sweep(start: f64, end: f64, clockwise: bool) -> f64 {
    let tau = std::f64::consts::TAU;
    let forward = (end - start).rem_euclid(tau);
    if clockwise {
        if forward == 0.0 {
            -tau
        } else {
            forward - tau
        }
    } else if forward == 0.0 {
        tau
    } else {
        forward
    }
}

/// Return ABB `MoveC`'s `CirPoint`: a point on the requested arc, halfway through its sweep.
///
/// ABB's first `MoveC` target is not the circle centre. Start → `CirPoint` → end determines the
/// circle and the direction, so the midpoint must lie on the requested CW/CCW sweep. The
/// refusals below are exact representability checks, not tolerance-bearing geometry policy.
fn circular_point(
    segment: &Segment,
    start: [f64; 3],
    end: [f64; 3],
) -> Result<[f64; 3], CodecError> {
    let [cx, cy] = segment
        .centre
        .ok_or_else(|| CodecError::Other("RAPID arc segment is missing its centre".to_string()))?;
    let (cx, cy) = (cx.value(), cy.value());
    let [sx, sy, sz] = start;
    let [ex, ey, ez] = end;

    for (name, value) in [
        ("start X", sx),
        ("start Y", sy),
        ("start Z", sz),
        ("end X", ex),
        ("end Y", ey),
        ("end Z", ez),
        ("centre X", cx),
        ("centre Y", cy),
    ] {
        if !value.is_finite() {
            return Err(CodecError::Other(format!(
                "cannot emit RAPID arc with non-finite {name} ({value})"
            )));
        }
    }
    if ez != sz {
        return Err(CodecError::Other(format!(
            "RAPID MoveC cannot emit an arc that rises from Z {sz} to Z {ez}"
        )));
    }
    if ex == sx && ey == sy {
        return Err(CodecError::Other(
            "RAPID MoveC cannot emit a full-turn arc whose end equals its start".to_string(),
        ));
    }

    let radius = libm::hypot(sx - cx, sy - cy);
    if !(radius.is_finite() && radius > 0.0) {
        return Err(CodecError::Other(format!(
            "RAPID arc has a non-finite or zero start radius ({radius})"
        )));
    }

    let start_angle = libm::atan2(sy - cy, sx - cx);
    let end_angle = libm::atan2(ey - cy, ex - cx);
    let middle = start_angle + signed_sweep(start_angle, end_angle, segment.clockwise) / 2.0;
    Ok([
        cx + radius * libm::cos(middle),
        cy + radius * libm::sin(middle),
        sz,
    ])
}

/// Why every route to RAPID output refuses. One text, so the routes cannot drift apart.
pub(crate) const RAPID_DISABLED: &str = "ABB RAPID output is disabled and nothing was written: the \
     emitter writes mm/min feedrates as mm/s speeddata (60 times too fast), defaults to a tool-up \
     pose, and silently drops splines and manual g-code. KUKA KRL (robot-krl) is a separate emitter \
     and is not affected";

/// **Disabled: always refuses, without reading `segments` or writing to `writer`.** See the module
/// header for the defects.
pub fn emit_rapid_to_writer<I, W>(
    _segments: I,
    _params: &EmitParams,
    _writer: &mut W,
) -> Result<(), CodecError>
where
    I: IntoIterator<Item = Result<Segment, CodecError>>,
    W: Write,
{
    Err(CodecError::Other(RAPID_DISABLED.to_string()))
}

/// Renders an ABB RAPID program from a stream of IR segments. Reached only by this module's tests; the
/// defects in the module header must be fixed before [`emit_rapid_to_writer`] calls it again.
#[cfg_attr(not(test), allow(dead_code))]
fn render_rapid<I, W>(segments: I, params: &EmitParams, writer: &mut W) -> Result<(), CodecError>
where
    I: IntoIterator<Item = Result<Segment, CodecError>>,
    W: Write,
{
    if params.cnc_frame.is_some() {
        return Err(CodecError::Other(
            "RAPID emit cannot carry cnc_frame: CNC WCS/tool/spindle/coolant fields are not ABB workobject/tooldata frames"
                .to_string(),
        ));
    }

    writeln!(writer, "MODULE DryProgram").map_err(|e| CodecError::Other(e.to_string()))?;
    writeln!(writer, "  ! Generated by Dry (DryMachina) Robotic Engine")
        .map_err(|e| CodecError::Other(e.to_string()))?;
    writeln!(writer, "  ! Coordinate System: Base / Tool0")
        .map_err(|e| CodecError::Other(e.to_string()))?;
    writeln!(writer, "  PROC main()").map_err(|e| CodecError::Other(e.to_string()))?;
    writeln!(writer, "    ConfL \\Off;").map_err(|e| CodecError::Other(e.to_string()))?;
    writeln!(writer, "    ConfJ \\Off;").map_err(|e| CodecError::Other(e.to_string()))?;

    let mut programmed_position = [0.0; 3];

    for item in segments {
        let seg = item?;
        if seg.kind == SegmentKind::Dwell {
            if let Some(secs) = seg.dwell_s {
                if !secs.is_finite() {
                    return Err(CodecError::Other(format!(
                        "cannot emit non-finite dwell ({secs}) as RAPID WaitTime"
                    )));
                }
                writeln!(writer, "    WaitTime {secs:.3};")
                    .map_err(|e| CodecError::Other(e.to_string()))?;
            }
            continue;
        }

        let mut start = programmed_position;
        for (index, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            if let Some(value) = seg.start[index] {
                let value = value.value();
                if !value.is_finite() {
                    return Err(CodecError::Other(format!(
                        "cannot emit non-finite RAPID start {axis} ({value})"
                    )));
                }
                start[index] = value;
            }
        }
        let mut end = start;
        for (index, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            if let Some(value) = seg.end[index] {
                let value = value.value();
                if !value.is_finite() {
                    return Err(CodecError::Other(format!(
                        "cannot emit non-finite RAPID end {axis} ({value})"
                    )));
                }
                end[index] = value;
            }
        }
        if seg.kind == SegmentKind::Arc && (seg.end[0].is_none() || seg.end[1].is_none()) {
            return Err(CodecError::Other(
                "RAPID arc segment needs an explicit end X and Y".to_string(),
            ));
        }
        programmed_position = end;

        let speed = seg.speed.value();
        if !speed.is_finite() {
            return Err(CodecError::Other(format!(
                "cannot emit non-finite RAPID speed ({speed})"
            )));
        }
        let speed = speed.max(1.0);
        let speed_str = format!("v{:.0}", speed.round());

        let orientation = unit_orientation(seg.orientation)
            .map_err(|error| CodecError::Other(format!("cannot emit RAPID segment: {error}")))?;
        let [q1, q2, q3, q4] = quaternion_from_direction(orientation);

        match seg.kind {
            SegmentKind::Line => {
                let [end_x, end_y, end_z] = end;
                let zone = if seg.is_rapid() { "z50" } else { "fine" };
                writeln!(
                    writer,
                    "    MoveL [[{end_x:.3}, {end_y:.3}, {end_z:.3}], [{q1:.6}, {q2:.6}, {q3:.6}, {q4:.6}], [0, 0, 0, 0], [9E9, 9E9, 9E9, 9E9, 9E9, 9E9]], {speed_str}, {zone}, tool0\\WObj:=wobj0;"
                )
                .map_err(|e| CodecError::Other(e.to_string()))?;
            }
            SegmentKind::Arc => {
                let [circle_x, circle_y, circle_z] = circular_point(&seg, start, end)?;
                let [end_x, end_y, end_z] = end;
                writeln!(
                    writer,
                    "    MoveC [[{circle_x:.3}, {circle_y:.3}, {circle_z:.3}], [{q1:.6}, {q2:.6}, {q3:.6}, {q4:.6}], [0, 0, 0, 0], [9E9, 9E9, 9E9, 9E9, 9E9, 9E9]], [[{end_x:.3}, {end_y:.3}, {end_z:.3}], [{q1:.6}, {q2:.6}, {q3:.6}, {q4:.6}], [0, 0, 0, 0], [9E9, 9E9, 9E9, 9E9, 9E9, 9E9]], {speed_str}, fine, tool0\\WObj:=wobj0;"
                )
                .map_err(|e| CodecError::Other(e.to_string()))?;
            }
            _ => {}
        }
    }

    writeln!(writer, "  ENDPROC").map_err(|e| CodecError::Other(e.to_string()))?;
    writeln!(writer, "ENDMODULE").map_err(|e| CodecError::Other(e.to_string()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    //! These pin the preserved renderer through [`render_rapid`], which no public route reaches. The
    //! refusal itself is pinned by `tests/disabled_outputs.rs`.

    use super::{quaternion_from_direction, render_rapid};
    use crate::emit::{CncFrame, EmitParams, FirmwareFlavor};
    use crate::ir::{Segment, SegmentKind};
    use crate::units::{Feedrate, Length, Volume};

    #[test]
    fn quaternion_for_aligned_direction_is_identity() {
        assert_eq!(
            quaternion_from_direction([0.0, 0.0, 1.0]),
            [1.0, 0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn quaternion_for_antipodal_direction_is_half_turn_about_x() {
        assert_eq!(
            quaternion_from_direction([0.0, 0.0, -1.0]),
            [0.0, 1.0, 0.0, 0.0]
        );
    }

    #[test]
    fn quaternion_for_general_direction_has_expected_components() {
        let actual = quaternion_from_direction([0.6, 0.0, 0.8]);
        let expected = [0.9486832980505138, 0.0, 0.31622776601683794, 0.0];
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-15, "{actual} != {expected}");
        }
        assert_eq!(actual[1].to_bits(), 0.0f64.to_bits(), "zero is canonical");
    }

    #[test]
    fn cnc_frame_is_refused_before_any_module_bytes_are_written() {
        let params = EmitParams {
            flavor: FirmwareFlavor::Rapid,
            cnc_frame: Some(CncFrame::default()),
            ..EmitParams::default()
        };
        let mut output = Vec::new();
        let error = render_rapid(
            std::iter::empty::<Result<Segment, crate::codec::CodecError>>(),
            &params,
            &mut output,
        )
        .expect_err("RAPID must not silently drop a CNC frame")
        .to_string();
        assert!(error.contains("cannot carry cnc_frame"), "{error}");
        assert!(
            output.is_empty(),
            "the refusal must precede the MODULE header"
        );
    }

    fn rapid_segment(kind: SegmentKind) -> Segment {
        Segment {
            start: [None, None, None],
            end: [None, None, None],
            travel: false,
            speed: Feedrate(1200.0),
            length: Length::ZERO,
            volume: Volume::ZERO,
            filament: Length::ZERO,
            width: None,
            height: None,
            kind,
            centre: None,
            clockwise: false,
            temperature: None,
            fan: None,
            flow: None,
            tool: None,
            at_feed: false,
            dwell_s: None,
            manual_gcode: None,
            orientation: None,
            control_points: None,
            power: None,
        }
    }

    fn mm(value: f64) -> Option<Length> {
        Some(Length::mm(value))
    }

    fn rapid_program(segments: Vec<Segment>) -> Result<String, String> {
        let params = EmitParams {
            flavor: FirmwareFlavor::Rapid,
            ..EmitParams::default()
        };
        let mut program = Vec::new();
        render_rapid(segments.into_iter().map(Ok), &params, &mut program)
            .map(|()| String::from_utf8(program).unwrap())
            .map_err(|error| error.to_string())
    }

    fn rapid_reference_segments() -> Vec<Segment> {
        vec![
            Segment {
                end: [mm(10.0), mm(0.0), mm(5.0)],
                travel: true,
                speed: Feedrate(3000.0),
                orientation: Some([0.0, 0.0, 1.0]),
                ..rapid_segment(SegmentKind::Line)
            },
            Segment {
                start: [mm(10.0), mm(0.0), mm(5.0)],
                end: [mm(20.0), mm(0.0), mm(5.0)],
                orientation: Some([0.0, 0.0, 1.0]),
                ..rapid_segment(SegmentKind::Line)
            },
            Segment {
                start: [mm(20.0), mm(0.0), mm(5.0)],
                end: [mm(30.0), mm(10.0), mm(5.0)],
                centre: Some([Length::mm(20.0), Length::mm(10.0)]),
                orientation: Some([0.6, 0.0, 0.8]),
                ..rapid_segment(SegmentKind::Arc)
            },
            Segment {
                at_feed: false,
                dwell_s: Some(1.5),
                ..rapid_segment(SegmentKind::Dwell)
            },
            Segment {
                start: [mm(30.0), mm(10.0), mm(5.0)],
                end: [mm(30.0), mm(20.0), mm(5.0)],
                speed: Feedrate(600.0),
                orientation: Some([0.0, -1.0, 0.0]),
                ..rapid_segment(SegmentKind::Line)
            },
        ]
    }

    fn rapid_line_to(end: [f64; 3]) -> Segment {
        Segment {
            start: [mm(0.0), mm(0.0), mm(0.2)],
            end: end.map(mm),
            ..rapid_segment(SegmentKind::Line)
        }
    }

    #[test]
    fn rapid_program_has_a_module_wrapper_and_absolute_targets() {
        let program = rapid_program(vec![Segment {
            end: [mm(100.0), mm(200.0), mm(300.0)],
            orientation: Some([0.0, 0.0, 1.0]),
            ..rapid_segment(SegmentKind::Line)
        }])
        .unwrap();
        for expected in [
            "MODULE DryProgram",
            "PROC main()",
            "MoveL [[100.000, 200.000, 300.000]",
            "ENDPROC",
            "ENDMODULE",
        ] {
            assert!(program.contains(expected), "missing {expected}:\n{program}");
        }
    }

    #[test]
    fn rapid_dwell_and_arc_direction_are_emitted_as_waittime_and_distinct_circle_points() {
        let mut ccw_segments = rapid_reference_segments();
        let ccw = rapid_program(ccw_segments.clone()).unwrap();
        assert!(ccw.contains("    WaitTime 1.500;\n"), "{ccw}");
        assert!(
            ccw.contains("MoveC [[27.071, 2.929, 5.000]"),
            "the first MoveC target must be a point on the CCW arc, not its centre:\n{ccw}"
        );

        ccw_segments[2].clockwise = true;
        let cw = rapid_program(ccw_segments).unwrap();
        assert!(
            cw.contains("MoveC [[12.929, 17.071, 5.000]"),
            "the clockwise sweep must put CirPoint on the opposite side:\n{cw}"
        );
        assert_ne!(
            ccw, cw,
            "opposite arc directions must not emit the same MoveC"
        );
    }

    #[test]
    fn rapid_movec_uses_the_segments_explicit_start_for_its_circle_point() {
        let segment = Segment {
            start: [mm(10.0), mm(0.0), mm(0.0)],
            end: [mm(0.0), mm(10.0), mm(0.0)],
            centre: Some([Length::mm(0.0), Length::mm(0.0)]),
            orientation: Some([0.0, 0.0, 1.0]),
            ..rapid_segment(SegmentKind::Arc)
        };

        let program = rapid_program(vec![segment]).unwrap();
        assert!(
            program.contains("MoveC [[7.071, 7.071, 0.000]"),
            "CirPoint must be derived from the segment's explicit start, not the previous modal position:\n{program}"
        );
    }

    /// This is a structural drift oracle only: no ABB controller or RobotStudio instance runs in CI.
    ///
    /// **The golden encodes the known speed defect**: it is authored at 3000, 1200 and 600 mm/min and reads
    /// `v3000`, `v1200` and `v600`, which RAPID takes as mm/s. It pins the preserved renderer's bytes, not
    /// correct output, and no public route produces it. The speed fix must replace it, which is why there
    /// is no `UPDATE_GOLDEN` path here.
    #[test]
    fn rapid_structural_golden_does_not_drift() {
        let program = rapid_program(rapid_reference_segments()).unwrap();
        let golden_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../conformance/reports/robot/reference-rapid.mod"
        );
        let golden = std::fs::read_to_string(golden_path).expect("RAPID structural golden exists");
        assert_eq!(
            program, golden,
            "RAPID output drifted from its structural golden"
        );
    }

    #[test]
    fn rapid_refuses_non_finite_motion_values() {
        let mut endpoint = rapid_line_to([10.0, 0.0, 0.2]);
        endpoint.end[0] = Some(Length(f64::NAN));

        let mut speed = rapid_line_to([10.0, 0.0, 0.2]);
        speed.speed = Feedrate(f64::INFINITY);

        let mut orientation = rapid_line_to([10.0, 0.0, 0.2]);
        orientation.orientation = Some([0.0, f64::NAN, 1.0]);

        let mut centre = rapid_line_to([10.0, 10.0, 0.0]);
        centre.kind = SegmentKind::Arc;
        centre.centre = Some([Length(f64::NEG_INFINITY), Length::mm(10.0)]);

        let dwell = Segment {
            at_feed: false,
            dwell_s: Some(f64::NAN),
            ..rapid_segment(SegmentKind::Dwell)
        };

        for (segment, expected) in [
            (dwell, "non-finite dwell"),
            (endpoint, "end X"),
            (speed, "speed"),
            (orientation, "finite non-zero magnitude"),
            (centre, "centre X"),
        ] {
            let error = rapid_program(vec![segment]).unwrap_err();
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    #[test]
    fn rapid_refuses_arc_shapes_that_movec_cannot_represent() {
        let mut missing_centre = rapid_line_to([10.0, 10.0, 0.0]);
        missing_centre.kind = SegmentKind::Arc;

        let mut helix = rapid_line_to([10.0, 10.0, 1.0]);
        helix.kind = SegmentKind::Arc;
        helix.centre = Some([Length::mm(0.0), Length::mm(10.0)]);

        let mut full_turn = rapid_line_to([0.0, 0.0, 0.2]);
        full_turn.kind = SegmentKind::Arc;
        full_turn.centre = Some([Length::mm(10.0), Length::mm(0.0)]);

        let mut zero_radius = rapid_line_to([10.0, 0.0, 0.2]);
        zero_radius.kind = SegmentKind::Arc;
        zero_radius.centre = Some([Length::mm(0.0), Length::mm(0.0)]);

        let mut missing_end_x = rapid_line_to([10.0, 10.0, 0.2]);
        missing_end_x.kind = SegmentKind::Arc;
        missing_end_x.end[0] = None;
        missing_end_x.centre = Some([Length::mm(0.0), Length::mm(10.0)]);

        let mut missing_end_y = rapid_line_to([10.0, 10.0, 0.2]);
        missing_end_y.kind = SegmentKind::Arc;
        missing_end_y.end[1] = None;
        missing_end_y.centre = Some([Length::mm(0.0), Length::mm(10.0)]);

        for (segment, expected) in [
            (missing_centre, "missing its centre"),
            (helix, "rises from Z"),
            (full_turn, "full-turn"),
            (zero_radius, "zero start radius"),
            (missing_end_x, "explicit end X and Y"),
            (missing_end_y, "explicit end X and Y"),
        ] {
            let error = rapid_program(vec![segment]).unwrap_err();
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }
}
