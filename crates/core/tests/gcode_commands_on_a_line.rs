//! Several commands on one line (#413).
//!
//! RepRapFirmware runs each of them. Marlin and Klipper run the first and read the words of the others as
//! its parameters. Import has no firmware, so it keeps a value only where both readings give it. A line that
//! begins with a move is the move that Marlin and Klipper make of it.

use dry_core::{
    apply_gated, emit_grbl_laser, emit_plasma_waterjet, emit_stream, import_gcode_with_map, verify,
    CncFrame, Contracts, CuttingParams, EmitParams, FirmwareFlavor, GcodeImportParams,
    ImportedGcode, LaserParams, OptimizeMode, Segment,
};

const BEFORE: &str = "M83\nT0\nM104 T0 S200\nM104 T1 S210\nM106 S51\nG1 X10 Y0 Z0.2 F600\n";
/// The line of a command that follows [`BEFORE`].
const LINE: usize = 7;

fn import(source: &str) -> ImportedGcode {
    import_gcode_with_map(source, &GcodeImportParams::default())
        .unwrap_or_else(|e| panic!("{source:?}: {e}"))
}

/// `lines` between a hot start and a printing move, which is the last segment.
fn printing(lines: &str) -> ImportedGcode {
    import(&format!("{BEFORE}{lines}\nG1 X77 E3\n"))
}

fn last(imported: &ImportedGcode) -> &Segment {
    imported.toolpath.segments.last().unwrap()
}

/// Tool, temperature and fan of the move after `lines`.
fn state(lines: &str) -> (Option<u32>, Option<f64>, Option<f64>) {
    let imported = printing(lines);
    let segment = last(&imported);
    (segment.tool, segment.temperature, segment.fan)
}

fn reported(imported: &ImportedGcode) -> Vec<(usize, &str)> {
    imported
        .unmodeled_commands
        .iter()
        .map(|c| (c.source_line, c.command.as_str()))
        .collect()
}

fn is_cold(imported: &ImportedGcode) -> bool {
    let contracts = Contracts {
        min_temp: Some(180.0),
        ..Contracts::default()
    };
    verify(&imported.toolpath, &contracts)
        .findings
        .iter()
        .any(|f| f.rule == "cold-extrusion")
}

fn rewrite(source: &str) -> Vec<String> {
    let imported = import(source);
    let spans: Vec<_> = imported
        .rewrite_spans()
        .iter()
        .map(|span| {
            apply_gated(
                &span.toolpath,
                &Contracts::default(),
                OptimizeMode::Safe,
                None,
            )
            .toolpath
        })
        .collect();
    imported
        .emit_source_preserving_spans(&spans, &EmitParams::default())
        .unwrap()
}

/// Each pair, in both orders. The two readings are written out as lines with one command each: RepRapFirmware
/// runs `a`, then `b`; the others run `a` with the `S` of `b`.
#[test]
fn every_pair_of_commands_is_applied_or_reported() {
    let commands = [
        "G21",
        "G90",
        "G91",
        "M82",
        "M83",
        "G92 E0",
        "G1 X20 E1",
        "G0 X30",
        "G2 X20 Y0 I5 J0 E1",
        "G4 P500",
        "M104 S20",
        "M104 T1 S30",
        "M109 S250",
        "M106 S102",
        "M107",
        "M221 S90",
        "T1",
        "M400",
        "G28",
        "M204 S500",
    ];
    for a in commands {
        for b in commands {
            let line = format!("{a} {b}");
            if b == "T1" {
                continue; // `a_tool_number_behind_another_command` has these.
            }
            let shared = b
                .split_once('S')
                .filter(|_| ["M104", "M109", "M106", "M221"].contains(&&a[..4.min(a.len())]));
            let mut one = match shared {
                Some((_, s)) => format!("{} S{s}", a.split(" S").next().unwrap()),
                None => a.to_string(),
            };
            if b.contains("T1") && matches!(a, "M104 S20" | "M109 S250" | "M221 S90") {
                one += " T1";
            }
            if a.starts_with("G2 ") && b == "G91" || a == "G0 X30" && b.starts_with("G2 ") {
                continue; // These arcs do not end on their circle.
            }
            if a == "G91" && b.starts_with("G2 ") {
                continue;
            }
            let imported = printing(&line);
            let (tool, temperature, fan) = state(&line);
            let (first, each) = (state(&one), state(&format!("{a}\n{b}")));
            assert_eq!(tool, first.0.filter(|_| first.0 == each.0), "{line}: tool");
            assert_eq!(
                temperature,
                first.1.filter(|_| first.1 == each.1),
                "{line}: temperature"
            );
            assert_eq!(fan, first.2.filter(|_| first.2 == each.2), "{line}: fan");

            let separate = printing(&format!("{a}\n{b}"));
            let flow = |imported: &ImportedGcode| last(imported).flow.unwrap_or(1.0);
            let larger = flow(&printing(&one)).max(flow(&separate));
            assert_eq!(flow(&imported), larger, "{line}: flow");
            let unscaled = |i: &ImportedGcode| last(i).filament.value() / flow(i);
            assert!(
                (unscaled(&imported) - unscaled(&separate)).abs() < 1e-9,
                "{line}: E"
            );
            assert_eq!(last(&imported).start, last(&separate).start, "{line}");
            assert_eq!(last(&imported).end, last(&separate).end, "{line}: mode");
            // `G2 X30` is no arc, so there the line is what RepRapFirmware makes of it.
            let is_move = ["G0", "G1", "G2"].contains(&a.split(' ').next().unwrap());
            let begins_with_move = is_move && !(a.starts_with("G2") && b == "G0 X30");
            let moves = if begins_with_move {
                &printing(&one)
            } else {
                &separate
            };
            assert_eq!(
                imported.toolpath.segments.len(),
                moves.toolpath.segments.len(),
                "{line}: moves"
            );

            let unmodelled = [a, b].iter().any(|c| {
                ["M400", "G28", "M204"].contains(&&c[..c.len().min(4)]) || c.starts_with("G28")
            });
            let one = printing(&one);
            let same = first == each && one.toolpath == separate.toolpath;
            if unmodelled || !same {
                let lines: Vec<_> = reported(&imported).iter().map(|(at, _)| *at).collect();
                // The relative `E` before an `M82` makes the filament of the next move unclear (F80).
                let expected = if b == "M82" && a.contains('E') {
                    vec![LINE, LINE + 1]
                } else {
                    vec![LINE]
                };
                assert_eq!(lines, expected, "{line}");
                assert_eq!(imported.unmodeled_commands[0].raw, line);
                if !same {
                    let names = [a, b].map(|c| c.split(' ').next().unwrap());
                    assert_eq!(imported.unmodeled_commands[0].command, names.join(" "));
                }
            }
        }
    }
}

#[test]
fn a_command_that_not_every_firmware_runs_cannot_hide_cold_extrusion() {
    for (line, name) in [
        ("G90 M104 S20", "G90 M104"),
        ("M104 S20 M106 S255", "M104 M106"),
        ("M106 S255 M104 S20", "M106 M104"),
        ("M104 S20 G90", ""),
        ("M221 S100 M104 S20", "M221 M104"),
        ("G92 E0 M104 S20", "G92 M104"),
        ("G4 P5 M104 S20", "G4 M104"),
        ("G1 X20 M104 S20", "G1 M104"),
        ("G28 M104 S20", "G28 M104"),
        ("M400 M109 S20", "M400 M109"),
        ("N5 G90 M104 S20*7", "G90 M104"),
        ("G90M104S20 ; M106", "G90 M104"),
        ("G90 T1 M104 T0 S20", "G90 T1 M104"),
        // Of these the parser keeps only the first command.
        ("G28 X M104 S20", "G28 M104"),
        ("  G28  X   M104 S20", "G28 M104"),
        ("M84 X Y E M104 S20", "M84 M104"),
        ("M862.3 P \"MK4\" M104 S20", "M862.3 M104"),
        // RepRapFirmware heats to 20, although import cannot read the command.
        ("G28XM104S20", "G28 M104"),
        ("G28 X M109S20", "G28 M109"),
        ("G90 M104 S 20", "G90 M104"),
        ("M104 S 20 G90", "M104 G90"),
        ("G90 E M104 Snope", "G90 M104"),
        // It takes the first of two values, the others the last.
        ("M104 S20 S210 G90", "M104 G90"),
        ("M104 S20 S210 G28 X", "M104 G28"),
        ("M104 S20 M106 S255 G28 X", "M104 M106 G28"),
    ] {
        let imported = printing(line);
        assert!(is_cold(&imported), "{line}");
        let expected: Vec<_> = Some((LINE, name))
            .filter(|(_, n)| !n.is_empty())
            .into_iter()
            .collect();
        assert_eq!(reported(&imported), expected, "{line}");
    }
    assert!(!is_cold(&printing("M104 S20 M104 S205")));
    let fan = state("M106 S255\nG90 M106 S 20");
    assert_eq!(fan, (Some(0), Some(200.0), None));
    let shared = import("M83\nM104 S200\nG90 M104 S 20\nG1 X5 E1 F600\n");
    assert_eq!(last(&shared).temperature, None);
    // Marlin and Klipper heat to the last `S`.
    assert_eq!(state("M104 S20 M106 S255 G28 X").1, None);
    // They heat tool 1, so from here on each tool has its own temperature.
    let shared = import("M83\nM104 S200\nM104 S200 M106 T1 S90\nT1\nG1 X5 E1 F600\n");
    assert_eq!(last(&shared).temperature, None);
}

/// Both readings of `M104 S20 M104 S210` end at 210: the last `S`, or the last command.
#[test]
fn readings_that_agree_are_applied_without_a_report() {
    for (line, expected) in [
        ("M104 S20 M104 S210", (Some(0), Some(210.0), Some(0.2))),
        ("G21 G90", (Some(0), Some(200.0), Some(0.2))),
        ("G90 M83", (Some(0), Some(200.0), Some(0.2))),
        ("G92 E0 G90", (Some(0), Some(200.0), Some(0.2))),
        ("M106 S102 G90", (Some(0), Some(200.0), Some(0.4))),
        ("T1 G21", (Some(1), Some(210.0), Some(0.2))),
        ("G90 F1500", (Some(0), Some(200.0), Some(0.2))),
    ] {
        assert_eq!(state(line), expected, "{line}");
        assert_eq!(reported(&printing(line)), [], "{line}");
    }
}

/// No printer firmware selects a tool there, and a mill does.
#[test]
fn a_tool_number_behind_another_command() {
    for line in [
        "G90 T1",
        "G92 E0 T1",
        "G1 X20 T1",
        "T0 T1",
        "G90 E T1",
        "M104 T0 S200 T1",
    ] {
        let imported = printing(line);
        assert_eq!(state(line).0, None, "{line}");
        let names = reported(&imported)[0].1;
        assert!(
            names.ends_with("T1") && names.contains(' '),
            "{line}: {names}"
        );
        assert!(
            is_cold(&imported),
            "{line}: the tools have their own heaters"
        );
        // The next tool change ends the doubt.
        let after = format!("{line}\nT1");
        assert_eq!(state(&after).0, Some(1), "{line}");
        assert_eq!(
            state(&after).1.is_some(),
            line != "M104 T0 S200 T1",
            "{line}"
        );
    }
    assert_eq!(state("N5 T1 E G21").0, Some(1));
    // A line number begins no command, so this is a single one.
    assert_eq!(reported(&printing("N5 G91 E")), []);
    // Behind a command that import does not model it selects (F73).
    assert_eq!(state("M400 T1").0, Some(1));
    assert_eq!(reported(&printing("M400 T1")), [(LINE, "T1")]);
    // Beside a third command it is in doubt like any other: tool 0 is cold on RepRapFirmware.
    assert_eq!(state("M400 T1 G90").0, None);
    assert_eq!(state("G28 X T1 G90").0, None);
    assert!(is_cold(&printing("G28 T1 M104 T0 S30")));
    // A parameter, and the tool that is active anyway.
    assert_eq!(state("G90 M106 S51 T1"), (Some(0), Some(200.0), Some(0.2)));
    assert_eq!(state("G90 E M106 S51 T1").0, Some(0));
    assert_eq!(state("G90 T0"), (Some(0), Some(200.0), Some(0.2)));
    assert_eq!(reported(&printing("G90 T0")), [(LINE, "G90 T0")]);
    assert_eq!(state("G90 T300"), (Some(0), Some(200.0), Some(0.2)));
}

/// While the active tool is not known, a heater command still sets its temperature.
#[test]
fn a_temperature_set_while_the_tool_is_unknown() {
    assert_eq!(state("G90 T1\nM104 S230").1, Some(230.0));
    assert_eq!(state("G90 T1\nM104 S230\nM104 T0 S20").1, None);
    assert_eq!(state("G90 T1\nM104 S230\nM104 T0 S230").1, Some(230.0));
    // Tool 0 had 200 when it was last the tool that is not known. It has 30 now, and tool 1 has 20.
    let named = "M104 T1 S20\nG90 T1\nM104 S200\nT0\nM104 S30\nG90 T1";
    assert_eq!(state(named).1, None);
    // One of the two tools has 230 now, and it is not known which.
    assert_eq!(state("G90 T1\nM104 S230\nT1").1, None);
    assert_eq!(state("M104 T0 S210\nG90 T1").1, Some(210.0));
    // Tools that share a nozzle.
    let shared = import("M83\nM104 S200\nG90 T1\nG1 X5 E1 F600\n");
    assert_eq!(last(&shared).temperature, Some(200.0));
}

/// (end in X, filament, temperature) of each move of `line`, and of the one after it.
fn moves(line: &str) -> Vec<(f64, f64, Option<f64>)> {
    printing(line).toolpath.segments[1..]
        .iter()
        .map(|s| (s.end[0].unwrap().value(), s.filament.value(), s.temperature))
        .collect()
}

#[test]
fn every_move_of_a_line_is_lifted() {
    let (hot, cold, probe) = (Some(200.0), Some(20.0), (77.0, 3.0, None));
    assert_eq!(
        moves("G90 G1 X20 E1 M104 S20 G1 X30 E2"),
        [(20.0, 1.0, hot), (30.0, 2.0, cold), probe]
    );
    assert_eq!(moves("G91 G1 X5 G90")[0], (15.0, 0.0, hot));
    // An arc in another plane has no form in the IR.
    assert_eq!(
        moves("G18\nG2 X20 Y0 I5 J0 E1 M106 S51"),
        [(77.0, 3.0, hot)]
    );
    assert_eq!(moves("G18\nG90 G2 X20 Y0 I5 J0 E1"), [(77.0, 3.0, hot)]);
    assert_eq!(moves("M84 X Y E M18 E37").len(), 1);
    // The `X` is a word of `M83`, and the text of `M624` is no move.
    assert_eq!(moves("G90 M83 X20").len(), 1);
    assert_eq!(moves("G90 E M83 X20").len(), 1);
    assert_eq!(moves("M624 AG1X50").len(), 1);
    // Notes that a Bambu printer plays.
    assert_eq!(moves("M1006 A0 B10 L100 C37 D10 M60 E37 F10 N60").len(), 1);

    let imported = printing("G90 G1 X20 E1 G1 X30 E2");
    assert_eq!(imported.segment_source_lines, [6, LINE, LINE, LINE + 1]);
    assert_eq!(imported.segment_for_source_line(LINE), Some(1));
    assert_eq!(reported(&imported), [(LINE, "G90 G1 G1")]);
    let error = imported
        .splice_motion_lines(&vec![String::new(); 4])
        .unwrap_err();
    assert_eq!(error.source_line, LINE);
}

/// Marlin and Klipper give a move the words of every command behind it, so a limit is judged with them.
#[test]
fn a_move_that_begins_a_line_has_all_its_words() {
    let hot = Some(200.0);
    assert_eq!(moves("G1 X20 M106 S255 E9")[0], (20.0, 9.0, hot));
    assert_eq!(moves("G1 Y5 M106 S255 X500")[0], (500.0, 0.0, hot));
    assert_eq!(moves("G1 X20 E1 G4 P9")[0], (20.0, 1.0, hot));
    let limits = Contracts {
        max_flow: Some(10.0),
        bounds: Some([[0.0, 200.0]; 3]),
        ..Contracts::default()
    };
    for (line, rule) in [
        ("G1 X20 M106 S255 E9", "max-flow"),
        ("G1 Y5 M106 S255 X500", "bounds"),
    ] {
        let imported = printing(line);
        let report = verify(&imported.toolpath, &limits);
        assert!(report.findings.iter().any(|f| f.rule == rule), "{line}");
        assert_eq!(reported(&imported), [(LINE, "G1 M106")], "{line}");
    }
    // `E`, feedrate and position go on from there.
    let after =
        |line: &str| last(&import(&format!("M82\nM104 S200\n{line}\nG1 X77 E10\n"))).clone();
    let next = after("G1 M106 S255 X20 E4 F900");
    assert_eq!(next.start[0].unwrap().value(), 20.0);
    assert_eq!(next.filament.value(), 6.0);
    assert_eq!(next.speed.0, 900.0);
    // RepRapFirmware makes the second move cold, or with another fan.
    assert_eq!(
        moves("G1 X20 E1 M104 S20 G1 X30 E2"),
        [(30.0, 2.0, None), (77.0, 3.0, None)]
    );
    let first = |line| printing(line).toolpath.segments[1].clone();
    assert_eq!(first("G1 X20 E1 M106 S255 G1 X30 E2").fan, None);
    assert_eq!(first("G1 X20 E1 M106 S51 G1 X30 E2").fan, Some(0.2));
}

/// After a leading `G92` they set the position to the words of the others, and RepRapFirmware does not.
#[test]
fn a_position_that_begins_a_line_has_all_its_words() {
    let start = |line| last(&printing(line)).start[0].unwrap().value();
    assert_eq!(start("G92 E0 M106 S51 X5"), 5.0);
    assert_eq!(
        reported(&printing("G92 E0 M106 S51 X5")),
        [(LINE, "G92 M106")]
    );
    let filament = |line| {
        let program = format!("M82\nG1 X10 Y0 Z0.2 E1 F600\nM106 S51\n{line}\nG1 X20 E9\n");
        last(&import(&program)).filament.value()
    };
    assert_eq!(filament("G92 X10 M106 S51 E5"), 4.0);
    // RepRapFirmware moves on from its own origin.
    assert_eq!(start("G92 X5 G1 E1"), 5.0);
}

/// Neither flow can be unset. The larger one is judged.
#[test]
fn the_larger_flow_counts() {
    let flow = |line| last(&printing(line)).flow;
    assert_eq!(flow("G90 M221 S50"), None);
    assert_eq!(flow("G90 M221 S150"), Some(1.5));
    assert_eq!(flow("M221 S50\nG90 M221 S20"), Some(0.5));
}

/// What import read before is still read.
#[test]
fn a_line_with_several_commands_does_not_refuse_the_file() {
    // `X8 Y8` belong to `M205`. No machine runs the arc that they would make of `G2`.
    let imported = printing("G2 X20 Y0 I5 J0 M205 X8 Y8");
    assert_eq!(imported.toolpath.segments.len(), 3);
    assert_eq!(reported(&imported), [(LINE, "G2 M205")]);
    // A full circle ends where it began, so only the move itself differs.
    let circle = printing("G2 X10 Y0 I5 J0 M106 S51 X8");
    assert_eq!(circle.toolpath.segments.len(), 3);
    assert_eq!(reported(&circle), [(LINE, "G2 M106")]);
    // On RepRapFirmware the arc has no words.
    for line in [
        "G2 M106 S51 X20 Y0 I5 J0 E1",
        "G90 G2 M106 S51 X20 Y0 I5 J0 E1",
    ] {
        assert_eq!(moves(line)[0], (20.0, 1.0, Some(200.0)), "{line}");
        assert_eq!(last(&printing(line)).start[0].unwrap().value(), 20.0);
        assert_eq!(reported(&printing(line)).len(), 1, "{line}");
    }
}

#[test]
fn text_is_not_a_command() {
    for line in [
        "M117 G91 M104 S20",
        "M117 T1",
        "M862.3 P \"M104 S20 \"",
        "M624 A3G1=",
        "M862.3 P \"a M104 S20 M1 b\"",
        "M486 A\"M104S20\" M1",
        "M1002 g29_flag : 1",
    ] {
        assert_eq!(state(line), (Some(0), Some(200.0), Some(0.2)), "{line}");
        assert_eq!(reported(&printing(line)).len(), 1, "{line}");
    }
    // The first command is run, and what follows `M117` is its text.
    assert_eq!(
        state("G90 M117 A1 M104 S20"),
        (Some(0), Some(200.0), Some(0.2))
    );
    assert_eq!(
        reported(&printing("G90 M117 A1 M104 S20")),
        [(LINE, "M117")]
    );
    // Import goes on in the old mode here, so the line has to be named.
    assert_eq!(reported(&printing("G90 E G91")), [(LINE, "G90 G91")]);
}

/// A mill runs every command of a line. Its programs, and those that may be a mill's, are read as before.
#[test]
fn a_program_of_a_mill_is_read_as_before() {
    let mill = import(
        "G21 G17 G90 G94\nT1 M6\nS9000 M3\nG90 G0 X5 Y5\nG91 G1 X5 F100\nG90 T2\nG1 X9\nM5 M9\n",
    );
    assert_eq!(reported(&mill), [(3, "M3"), (8, "M5")]);
    assert_eq!(last(&mill).tool, Some(1));
    // An `E` beside a command of a mill, or on a command that is not a move, is no extruder.
    for start in [
        "T1 M6\nS5000 M3\nG187 P2 E0.025\n",
        "G187 P2 E0.025\n",
        "T1 M6\nG1 X1 E1 F500\n",
        "",
    ] {
        let read = |line: &str| import(&format!("{start}G0 X1 Y0 Z5 F500\n{line}\n"));
        let end = |line: &str| last(&read(line)).end.map(|v| v.unwrap().value());
        assert_eq!(end("G91 G1 X9 Y6 G90"), [9.0, 6.0, 5.0], "{start}");
        assert_eq!(end("G1 X9 M1 Y6"), [9.0, 6.0, 5.0], "{start}");
        assert_eq!(end("G2 G17 X10 Y0 I4.5 J0"), [10.0, 0.0, 5.0], "{start}");
        let tool = last(&read("T1\nG90 X9 T2\nG1 X8")).tool;
        assert_eq!(tool, Some(1), "{start}");
        let before = read("").toolpath.segments.len();
        let after = read("G0 X30 G43 H1 Z5").toolpath.segments.len();
        assert_eq!(after, before + 1, "{start}");
    }
}

/// The same for what Dry writes for a mill, a laser or a plasma cutter, with a frame and without.
#[test]
fn the_output_of_every_cnc_emitter_is_read_as_before() {
    let design = "G0 X1 Y1 Z5 F500\nG1 X9 F500\nG1 Y9\nG0 Z9\n";
    let toolpath = import(design).toolpath;
    let mut programs = Vec::new();
    for flavor in [
        FirmwareFlavor::Rs274,
        FirmwareFlavor::Grbl,
        FirmwareFlavor::Siemens,
        FirmwareFlavor::Heidenhain,
        FirmwareFlavor::Haas,
    ] {
        for cnc_frame in [
            None,
            Some(CncFrame {
                wcs: Some(54),
                tool: Some(1),
                spindle_rpm: Some(5000.0),
                coolant: Some(true),
            }),
        ] {
            let params = EmitParams {
                flavor,
                cnc_frame,
                ..EmitParams::default()
            };
            let lines = emit_stream(toolpath.segments.iter().cloned().map(Ok), &params);
            programs.push((format!("{flavor:?}"), lines.unwrap()));
        }
    }
    let mut cut = toolpath.clone();
    for segment in &mut cut.segments {
        segment.travel &= segment.end[2].unwrap().value() > 5.0;
        segment.at_feed = false;
        segment.power = Some(100.0);
    }
    let laser = emit_grbl_laser(&cut, &LaserParams::default());
    programs.push(("laser".to_string(), laser.unwrap()));
    let plasma = emit_plasma_waterjet(&cut, &CuttingParams::default());
    programs.push(("plasma".to_string(), plasma.unwrap()));

    let mut read = 0;
    for (name, lines) in programs {
        let program = lines.join("\n");
        // Heidenhain's own language is not G-code.
        if import_gcode_with_map(&program, &GcodeImportParams::default()).is_err() {
            assert_eq!(name, "Heidenhain");
            continue;
        }
        read += 1;
        let imported = import(&format!(
            "{program}\nG21 G90\nT1\nG0 X1 Y1 Z5 F500\nG91 G1 X9 Y6 G90\nG90 X8 T2\nG1 X7\n"
        ));
        let end = last(&imported);
        assert_eq!(
            end.start.map(|v| v.unwrap().value()),
            [8.0, 6.0, 5.0],
            "{name}"
        );
        assert_eq!(end.tool, Some(1), "{name}");
    }
    assert_eq!(read, 11);
}

#[test]
fn a_rewrite_copies_such_a_line_and_does_not_rely_on_it() {
    // No tool change here: after one, the flow is unknown anyway.
    let program = |line: &str| {
        let start = "M83\nM104 S200\nG1 X10 Y0 Z0.2 F600\nG1 X20 E1\n";
        rewrite(&format!("{start}{line}\nG1 X30 E1\nG1 X40 E1\n"))
    };
    let written = |line: &str| program(line).iter().filter(|l| *l == "G21").count();
    // Known as before: the moves after the line are written anew.
    for line in [
        "M104 S20 M106 S255",
        "G21 G90",
        "G90 M104 S20",
        "M221 S90 M107",
    ] {
        assert!(program(line).contains(&line.to_string()), "{line}");
        assert_eq!(written(line), 2, "{line}");
    }
    // Unknown mode of the axes, unit or mode of `E`: they are copied.
    for line in [
        "G21 G91",
        "G90 G20",
        "G90 M82",
        "G90 E G91",
        "G90 M221 S110",
        "M221 S90 M106 S255",
    ] {
        let program = program(line);
        assert_eq!(written(line), 1, "{line}");
        let end = [line, "G1 X30 E1", "G1 X40 E1"];
        assert_eq!(program[program.len() - 3..], end, "{line}");
    }
    // The feedrate of the line is not taken for the one in force.
    let after = program("M104 S200 G1 F900");
    assert_eq!(after.last().unwrap(), "G1 X40 E2", "{after:?}");
    // Only one reading moves, extrudes or sets the feedrate, although the line begins with a heater.
    let after = |line: &str, next: &str| {
        let program = format!("M82\nM104 S200\nG1 X10 Y0 Z0.2 F600\nG1 X20 E1\n{line}\n{next}\n");
        let mut moves = rewrite(&program);
        moves.retain(|line| line.starts_with("G1"));
        moves.pop().unwrap()
    };
    assert_eq!(after("M104 S200 G1 X30", "G1 X20 Y5"), "G1 X20 Y5");
    assert_eq!(after("M104 S200 G1 X30", "G91\nG1 X5"), "G1 X5");
    assert_eq!(after("M104 S200 G1 X20 E9", "G1 X40 E10"), "G1 X40 E10");
    assert!(after("M104 S200 G1 F900", "G1 X40 F600").contains("F600"));
    // Both readings give the value that was in force before it became unknown, by chance.
    let tool = |line: &str| {
        let program = format!("M83\nG1 X10 Y0 Z0.2 F600\nM221 S90\nT0\n{line}\nG1 X30 E1\n");
        let mut written = rewrite(&program);
        let at = written.iter().rposition(|l| line.ends_with(l.as_str()));
        written.split_off(at.unwrap() + 1)
    };
    assert_eq!(tool("M106 S51 M221 S90").last().unwrap(), "G1 X30 E1");
    let restated = tool("M221 S90\nG90 G1 F600");
    assert!(!restated.concat().contains("F600"), "{restated:?}");
    let bare = rewrite("M83\nG0 X1 Y1 Z1 F600\nG90 G1 X2\nX30 Y2 Z1 E1\n");
    assert_eq!(bare.last().unwrap(), "X30 Y2 Z1 E1");

    // The first of two such lines makes a mode unknown, and the second does not state it on every firmware.
    let layers = |start: &str, line: &str, next: &str| {
        let written = rewrite(&format!("{start}\n{line}\n{line}\n{next}\n"));
        let at = written.iter().rposition(|l| l == line).unwrap();
        written[at + 1..].join("\n")
    };
    let hot = "G21\nG90\nM83\nM104 S200\nG1 X45 Y21 Z0.2 F900";
    let moves = "G0 X23 Y50\nG0 X40 Y9";
    let extruding = "G1 X23 Y50 E1\nG1 X40 Y9 E2";
    for (start, line, next) in [
        (hot, "M104 S200 G91", moves),
        (hot, "M104 S200 G20", moves),
        (
            "M82\nM104 S200\nG1 X45 Y21 Z0.2 F900",
            "G92 E0 M83",
            extruding,
        ),
        (
            "M83\nM104 S200\nG0 X45 Y21 Z0.2 F900",
            "G90 G1 F900",
            "X23 Y50\nX40 Y9",
        ),
    ] {
        assert_eq!(layers(start, line, next), next, "{line}");
        // On lines of their own both count, and the moves are written anew, with their modes.
        let (heat, mode) = line.split_at(line.rfind(['G', 'M']).unwrap());
        let restated = |lines: &str| {
            let written = rewrite(&format!("{start}\n{lines}\n{next}\n"));
            written.iter().filter(|line| *line == "G21").count()
        };
        let split = restated(&format!("{}\n{mode}", heat.trim_end()));
        assert!(split > restated(&format!("{line}\n{line}")), "{line}");
    }

    // In a program that calls macros every command runs, because Marlin and Klipper cannot call them.
    let jump = rewrite(
        "G21\nG90\nM83\nG1 X1 Y1 Z1 F600\nM98 P9\nG21 G90\nM83\nG1 X2 Y2 Z2 F600\nG1 X5 E1\n",
    );
    assert_eq!(jump.last().unwrap(), "G1 X5 E1", "{jump:?}");
    assert_eq!(jump.iter().filter(|line| *line == "G21").count(), 3);
}
