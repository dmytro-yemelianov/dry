//! Which tool and which nozzle temperature an imported move has (#385).
//!
//! On `M104 T1 S20` and other printer commands `T` is a parameter. It does not select the tool.

use dry_core::{
    apply_gated, import_gcode_with_map, verify, Contracts, EmitParams, GcodeImportParams,
    ImportedGcode, OptimizeMode,
};

fn import(source: &str) -> ImportedGcode {
    import_gcode_with_map(source, &GcodeImportParams::default())
        .unwrap_or_else(|e| panic!("{source:?}: {e}"))
}

/// The tool and temperature of every move.
fn moves(source: &str) -> Vec<(Option<u32>, Option<f64>)> {
    import(source)
        .toolpath
        .segments
        .iter()
        .map(|s| (s.tool, s.temperature))
        .collect()
}

fn reported(source: &str) -> Vec<(usize, String)> {
    import(source)
        .unmodeled_commands
        .into_iter()
        .map(|c| (c.source_line, c.command))
        .collect()
}

fn rewrite(source: &str, mode: OptimizeMode) -> Vec<String> {
    let imported = import(source);
    let spans: Vec<_> = imported
        .rewrite_spans()
        .into_iter()
        .map(|span| apply_gated(&span.toolpath, &Contracts::default(), mode, None).toolpath)
        .collect();
    imported
        .emit_source_preserving_spans(&spans, &EmitParams::default())
        .unwrap()
}

/// The moves that `verify --min-temp 180` calls cold.
fn cold(source: &str) -> Vec<usize> {
    let contracts = Contracts {
        min_temp: Some(180.0),
        ..Contracts::default()
    };
    verify(&import(source).toolpath, &contracts)
        .findings
        .iter()
        .filter(|f| f.rule == "cold-extrusion")
        .filter_map(|f| f.segment)
        .collect()
}

#[test]
fn a_heater_command_does_not_select_the_tool_it_names() {
    let source = "M83\nM104 S200 T1\nG1 X10 Y0 Z0.2 E1 F1800\n";
    assert_eq!(moves(source), [(None, None)]);
    assert_eq!(moves("T0\nG90 M204 T4000\nG1 X1 F600\n"), [(Some(0), None)]);
    for command in [
        "M104 S200 T1",
        "M109 T1 S200",
        "M109 R200 T1",
        "N5 M104 T1 S200*7",
    ] {
        let source = format!("M83\nT0\nM104 S210\n{command}\nG1 X1 E1 F600\nT1\nG1 X2 E1\n");
        assert_eq!(
            moves(&source),
            [(Some(0), Some(210.0)), (Some(1), Some(200.0))],
            "{command}"
        );
        assert_eq!(reported(&source), [], "{command}");
    }
}

#[test]
fn a_tool_set_cold_before_its_change_extrudes_cold() {
    let source = "M83\nT0\nM104 S200\nM104 T1 S20\nT1\nG1 X0 Y0 Z0.2 F600\nG0 X10 E.1\n";
    assert_eq!(moves(source), [(Some(1), Some(20.0)); 2]);
    assert_eq!(cold(source), [1]);
}

#[test]
fn heating_one_tool_leaves_the_temperature_of_the_printing_one() {
    let source = "M83\nM104 T0 S210\nM104 T1 S150\nT0\nG1 X0 Y0 Z0.2 F600\nG1 X10 E1\n\
                  M104 T1 S230\nG1 X20 E1\nM104 T0 S150\nT1\nG1 X30 E1\nM104 S235\nG1 X40 E1\n\
                  T0\nG1 X50 E1\nM109 S215\nG1 X60 E1\nT1\nG1 X70 E1\n";
    assert_eq!(
        moves(source),
        [
            (Some(0), Some(210.0)),
            (Some(0), Some(210.0)),
            (Some(0), Some(210.0)),
            (Some(1), Some(230.0)),
            (Some(1), Some(235.0)),
            (Some(0), Some(150.0)),
            (Some(0), Some(215.0)),
            (Some(1), Some(235.0)),
        ]
    );
    assert_eq!(cold(source), [5]);
}

/// Firmware starts with tool 0 active, so a file with one tool need not select it.
#[test]
fn a_single_tool_file_has_its_temperature_with_and_without_a_tool_number() {
    for (heat, select, tool) in [
        ("M104 S210\nM109 S210", "", None),
        ("M104 S210\nM109 S210", "T0\n", Some(0)),
        ("M104 S210 T0\nM109 S210 T0", "", None),
        ("M104 S210 T0\nM109 S210 T0", "T0\n", Some(0)),
    ] {
        for source in [
            format!("M83\n{heat}\n{select}G1 X0 Y0 Z0.2 F600\nG1 X10 E1\n"),
            format!("M83\n{select}{heat}\nG1 X0 Y0 Z0.2 F600\nG1 X10 E1\n"),
        ] {
            assert_eq!(moves(&source), [(tool, Some(210.0)); 2], "{source}");
            assert!(cold(&source).is_empty(), "{source}");
        }
    }
}

/// With several filaments and one nozzle, `T` changes the filament and `M104` names no tool.
#[test]
fn without_named_heaters_a_tool_change_keeps_the_temperature() {
    let source = "M83\nM104 S220\nT0\nG1 X0 Y0 Z0.2 F600\nG1 X10 E1\nT1\nG1 X20 E1\nM104 S230\n\
                  G1 X30 E1\nT0\nG1 X40 E1\n";
    let temperatures: Vec<_> = moves(source).into_iter().map(|(_, t)| t).collect();
    assert_eq!(temperatures, [220.0, 220.0, 220.0, 230.0, 230.0].map(Some));
    assert!(cold(source).is_empty());
}

/// `T255`, `T1000` and `T1100` on a Bambu printer unload or change the coordinate offset.
#[test]
fn bambu_pseudo_tools_do_not_change_the_nozzle() {
    let source = "M83\nM104 T0 S220\nT0\nG1 X1 E1 F600\nT1000\nG1 X2 E1\nM109 S225\nT1100\n\
                  G1 X3 E1\nT255\nG1 X4 E1\nT0\nG1 X5 E1\n";
    assert_eq!(
        moves(source),
        [
            (Some(0), Some(220.0)),
            (Some(1000), Some(220.0)),
            (Some(1100), Some(225.0)),
            (Some(255), Some(225.0)),
            (Some(0), Some(225.0)),
        ]
    );
}

/// The file heats its tools by number and never this one, so its temperature is not known.
#[test]
fn a_tool_that_a_file_with_named_heaters_never_heats_has_no_temperature() {
    let source = "M83\nM104 T0 S210\nT0\nG1 X1 Y0 Z0.2 E1 F600\nT1\nG1 X2 E1\nT0\nG1 X3 E1\n";
    assert_eq!(
        moves(source),
        [
            (Some(0), Some(210.0)),
            (Some(1), None),
            (Some(0), Some(210.0)),
        ]
    );
    assert_eq!(cold(source), [1]);
}

#[test]
fn what_a_command_with_a_tool_number_does_is_reported_if_import_leaves_it_out() {
    for (command, name) in [
        ("M204 T4000", "M204"),
        ("M200 D1.75 T1", "M200"),
        ("M900 K0.02 T1", "M900"),
        ("M701 T1", "M701"),
        ("M600 T1", "M600"),
        ("M218 T1 X20", "M218"),
        ("M620.1 E1 F523 T240", "M620.1"),
        // The factor belongs to one tool. The one that prints may be another.
        ("M221 S90 T1", "M221"),
        // No temperature, or no such tool.
        ("M104 T1", "M104"),
        ("M104 S200 T-1", "M104"),
        ("M104 S200 T0.5", "M104"),
        ("M104 S200 T", "M104"),
    ] {
        let source = format!("M83\nT0\nM104 S210\n{command}\nG1 X1 E1 F600\n");
        assert_eq!(moves(&source), [(Some(0), Some(210.0))], "{command}");
        assert_eq!(reported(&source), [(4, name.to_string())], "{command}");
        assert_eq!(import(&source).toolpath.segments[0].flow, None, "{command}");
    }
    // A line that begins with `T` is a tool change. RepRapFirmware heats as well, the others do not.
    let source = "M83\nT0\nM104 S210\nT1 M104 S150\nG1 X1 E1 F600\n";
    assert_eq!(moves(source), [(Some(1), None)]);
    assert_eq!(reported(source), [(4, "T1 M104".to_string())]);
}

/// On a mill `T` selects a tool on any line, before or after the other words.
#[test]
fn a_tool_number_beside_a_cnc_command_still_selects() {
    for line in [
        "T3 M6",
        "M6 T3",
        "M06 T03",
        "N10 T3 M06",
        "T3",
        "M5 T3",
        "M1 T3",
        "G43 H3 T3",
        "G28 T3",
        "G54 T3",
    ] {
        let source = format!("G21 G90\nT1 M6\nG0 X0 Y0 Z5\n{line}\nG1 X5 F100\n");
        let tools: Vec<_> = moves(&source).into_iter().map(|(tool, _)| tool).collect();
        assert_eq!(tools, [Some(1), Some(3)], "{line}");
    }
}

/// A temperature inherited while no heater was named does not count as the tool's own afterwards.
#[test]
fn naming_a_heater_ends_the_shared_temperature() {
    let source = "M83\nM104 S200\nT1\nM104 T0 S0\nG1 X1 Y0 Z0.2 E1 F600\n";
    assert_eq!(moves(source), [(Some(1), None)]);
    assert_eq!(cold(source), [0]);
    let source = "M83\nT0\nM109 S200\nG1 X1 Y0 Z0.2 E1 F600\nT1\nM104 T0 S150\nG1 X2 E1\n";
    assert_eq!(moves(source), [(Some(0), Some(200.0)), (Some(1), None)]);
    assert_eq!(cold(source), [1]);
    // The tool that was active when the temperature was set has it.
    let source = "M83\nT1\nM104 S200\nM104 T0 S0\nG1 X1 E1 F600\nT0\nG1 X2 E1\nT1\nG1 X3 E1\n";
    assert_eq!(
        moves(source),
        [
            (Some(1), Some(200.0)),
            (Some(0), Some(0.0)),
            (Some(1), Some(200.0)),
        ]
    );
}

/// Tools that share a nozzle look the same as separate ones once a heater command names a tool.
#[test]
fn a_shared_nozzle_named_once_is_judged_as_separate_nozzles() {
    let source = "M83\nM104 S220\nM109 S220 T0\nT0\nG1 X1 Y0 Z0.2 E1 F600\nT1\nG1 X2 E1\n";
    assert_eq!(moves(source), [(Some(0), Some(220.0)), (Some(1), None)]);
    assert_eq!(cold(source), [1]);
}

#[test]
fn a_tool_number_on_another_command_cannot_hide_cold_extrusion() {
    for line in [
        "G34 T1",
        "G29 P1 T1",
        "M42 P4 S255 T1",
        "M43 S1 T1",
        "M24 S0 T1",
        "G12 P1 S1 T1",
        "M86 S60 T1",
        "M453 S1 T1",
    ] {
        let source = format!("M83\nM104 T0 S20\nM104 T1 S210\nT0\n{line}\nG1 X1 Y0 Z0.2 E1 F600\n");
        assert_eq!(moves(&source), [(Some(0), Some(20.0))], "{line}");
        assert_eq!(cold(&source), [0], "{line}");
        let command = line.split(' ').next().unwrap().to_string();
        assert_eq!(reported(&source), [(5, command)], "{line}");
    }
}

/// Outside the list a `T` still selects, and unless the line is a tool change of a mill, import says so.
#[test]
fn a_selection_by_another_command_is_reported() {
    for line in ["G28 T3", "G33 T3", "M5 T3", "M1 T3", "G54 T3", "M307 H1 T3"] {
        let source = format!("T1\nG1 X1 F600\n{line}\nG1 X2\n");
        assert_eq!(moves(&source)[1].0, Some(3), "{line}");
        assert_eq!(reported(&source), [(3, "T3".to_string())], "{line}");
    }
}

#[test]
fn a_mill_tool_change_is_read_as_before() {
    for (line, tool, temperature) in [
        ("M6 T3", 3, None),
        ("T3 M6", 3, None),
        ("G43 H3 T3", 3, None),
        ("M6 T3 M200", 3, None),
        ("G43 H3 T3 M200", 3, None),
        ("T3 M6 T4", 4, None),
        ("T3 M5 T4", 4, None),
        ("M104 S200 M6 T3", 3, None),
        ("M6 T3 M104 S200", 1, Some(200.0)),
        ("T3 M6 M104 S200", 1, Some(200.0)),
    ] {
        let source = format!("T1\nG1 X1 F600\n{line}\nG1 X2\n");
        assert_eq!(moves(&source)[1], (Some(tool), temperature), "{line}");
        assert!(reported(&source).is_empty(), "{line}");
    }
}

#[test]
fn rewriting_copies_the_lines_of_other_tools() {
    let commands = [
        "M104 T0 S210",
        "T0",
        "M104 S230 T1",
        "M109 T1 S230",
        "M221 S90 T1",
        "M204 T4000",
        "T1",
        "M104 T0 S150 ; idle",
    ];
    let mut source = String::from("M83\nG1 X0 Y0 Z0.2 F600\n");
    for (i, command) in commands.iter().enumerate() {
        source += &format!("{command}\nG1 X{} E1\n", 10 * (i + 1));
    }
    for mode in [
        OptimizeMode::Safe,
        OptimizeMode::Balanced,
        OptimizeMode::Max,
    ] {
        let rewritten = rewrite(&source, mode);
        let kept: Vec<_> = rewritten
            .iter()
            .filter(|line| commands.contains(&line.as_str()))
            .collect();
        assert_eq!(kept, commands.iter().collect::<Vec<_>>(), "{mode:?}");
    }
}
