//! What the engine makes of many G-code programs, in one process: for `tools/engine_model_diff.py`.
//!
//! Each line of the input is `[whether to rewrite it, program]` in JSON, and is answered with one line,
//! `{"imports": [no firmware named, Klipper, Marlin, RepRapFirmware], "rewrites": {"safe": [relative E, absolute E], ...}}`.
//! An import is `{"segments": [IR], "lines": [source line of each], "reported": [source lines]}`, or `{"error": text}`, or
//! null if it is the one without a firmware. The CLI has no output with the segments and their lines. The rewrites
//! are those of `dry rewrite-gcode` without a profile, and the tool compares a part of them with the CLI's.

use dry_core::emit::{FirmwareFlavor, Kinematics};
use dry_core::{
    apply_gated, import_gcode_reader_with_map, optimize_pipeline, Contracts, EmitParams,
    ImportedGcode, OptimizeMode, Profile, Toolpath,
};
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};

const FLAVORS: [Option<&str>; 4] = [None, Some("klipper"), Some("marlin"), Some("duet")];

type Mode = (&'static str, fn(&Toolpath) -> Toolpath);

const MODES: [Mode; 5] = [
    ("plain", |span| span.clone()),
    ("optimize", optimize_pipeline),
    ("safe", |span| gated(span, OptimizeMode::Safe)),
    ("balanced", |span| gated(span, OptimizeMode::Balanced)),
    ("max", |span| gated(span, OptimizeMode::Max)),
];

fn gated(span: &Toolpath, mode: OptimizeMode) -> Toolpath {
    apply_gated(span, &Contracts::default(), mode, None).toolpath
}

/// As the CLI imports with a profile that names a firmware and nothing else, or without one.
fn import(program: &str, flavor: Option<&str>) -> Result<ImportedGcode, String> {
    let profile = flavor.map(|name| {
        let text = json!({ "firmware": { "flavor": name } }).to_string();
        Profile::from_json(&text).expect("the profile is valid")
    });
    let params = profile.as_ref().map(Profile::gcode_import_params);
    let mut imported =
        import_gcode_reader_with_map(program.as_bytes(), &params.unwrap_or_default())
            .map_err(|error| error.to_string())?;
    imported.read_as(profile.as_ref().and_then(Profile::stated_flavor));
    Ok(imported)
}

fn claims(imported: &Result<ImportedGcode, String>) -> Value {
    match imported {
        Ok(imported) => {
            let reported = imported.unmodeled_commands.iter();
            json!({
                "segments": imported.toolpath.segments,
                "lines": imported.segment_source_lines,
                "reported": reported.map(|command| command.source_line).collect::<Vec<_>>(),
            })
        }
        Err(error) => json!({ "error": error }),
    }
}

fn rewrite(imported: &ImportedGcode, mode: Mode, absolute_e: bool) -> String {
    let spans: Vec<_> = (imported.rewrite_spans().iter())
        .map(|span| mode.1(&span.toolpath))
        .collect();
    let params = EmitParams {
        relative_e: !absolute_e,
        travel_g1_e0: false,
        five_axis: false,
        kinematics: Kinematics::default(),
        flavor: FirmwareFlavor::Marlin,
        ..EmitParams::default()
    };
    let lines = imported.emit_source_preserving_spans(&spans, &params);
    lines.expect("what is imported can be rewritten").join("\n") + "\n"
}

fn main() {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let (wanted, program): (bool, String) = serde_json::from_str(&line.unwrap()).unwrap();
        let imports = FLAVORS.map(|flavor| import(&program, flavor));
        let mut answers = imports.each_ref().map(claims);
        for named in 1..answers.len() {
            if answers[named] == answers[0] {
                answers[named] = Value::Null;
            }
        }
        let mut rewrites = Map::new();
        if let (true, Ok(imported)) = (wanted, &imports[0]) {
            for mode in MODES {
                let texts = [false, true].map(|absolute_e| rewrite(imported, mode, absolute_e));
                rewrites.insert(mode.0.into(), json!(texts));
            }
        }
        let answer = json!({ "imports": answers, "rewrites": rewrites });
        writeln!(out, "{answer}").unwrap();
        out.flush().unwrap();
    }
}
