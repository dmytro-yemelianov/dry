//! What the engine makes of many G-code programs, in one process: for `tools/engine_model_diff.py`.
//!
//! The first line of the input is a profile with the limits of the reviews. Each line after it is `[whether to rewrite it,
//! whether to review it, program]` in JSON, and is answered with one line, `{"imports": [no firmware named, Klipper,
//! Marlin, RepRapFirmware], "reviews": [the same four], "rewrites": [the same four]}`. An import is `{"error": text}` or
//! the public fields of `ImportedGcode`. The CLI has no output with the segments and their lines. A rewrite is `{"safe":
//! [relative E, absolute E], ...}`, as `dry rewrite-gcode` writes it with a profile that names the firmware and nothing
//! else. A review is what `dry review-gcode` finds with the limits, `{"findings": {rule: [source lines]}, "unchecked":
//! {rule: [source lines]}, "severities": [[rule, severity]]}`; the report names only the first move that a rule did not check, and here are all. Null is the
//! same as without a firmware. The tool compares a part of all this with the CLI.

use dry_core::emit::{FirmwareFlavor, Kinematics};
use dry_core::{
    apply_gated, import_gcode_reader_with_map, optimize_pipeline, verify, Contracts, EmitParams,
    ImportedGcode, OptimizeMode, Profile, Report, Toolpath,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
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
                "toolpath": imported.toolpath,
                "source_lines": imported.source_lines,
                "segment_source_lines": imported.segment_source_lines,
                "source_line_segments": imported.source_line_segments,
                "unmodeled_commands": reported
                    .map(|left| json!({ "source_line": left.source_line, "command": left.command, "raw": left.raw }))
                    .collect::<Vec<_>>(),
            })
        }
        Err(error) => json!({ "error": error }),
    }
}

/// How many moves each `not-checked` finding is about: `RULE was not checked on N moves...: VALUE is unknown`.
fn unchecked(report: &Report) -> BTreeMap<(String, String), usize> {
    let findings = report.findings.iter().filter(|f| f.rule == "not-checked");
    findings
        .map(|finding| {
            let (rule, rest) = finding.message.split_once(" was not checked on ").unwrap();
            let (moves, value) = rest.split_once(": ").unwrap();
            let count = moves.split(' ').next().unwrap().parse().unwrap();
            ((rule.to_string(), value.to_string()), count)
        })
        .collect()
}

/// The lines whose moves each rule did not check: those with which its number of such moves grows.
fn unchecked_lines(imported: &ImportedGcode, report: &Report) -> BTreeMap<String, BTreeSet<usize>> {
    let lines = &imported.segment_source_lines;
    let mut found: BTreeMap<_, BTreeSet<usize>> = BTreeMap::new();
    let whole = unchecked(report);
    if whole.is_empty() {
        return BTreeMap::new();
    }
    if unchecked(&verify(&imported.toolpath, &report.contracts)) != whole {
        // Two firmwares push different amounts, and such a finding covers what comes after its first move.
        for finding in report.findings.iter().filter(|f| f.rule == "not-checked") {
            let rule = finding.message.split(' ').next().unwrap().to_string();
            let from = finding.segment.unwrap_or(0);
            found.entry(rule).or_default().extend(&lines[from..]);
        }
        return found;
    }
    let mut part = Toolpath {
        segments: Vec::new(),
        ..imported.toolpath.clone()
    };
    let mut before = BTreeMap::new();
    let mut of_value: BTreeMap<_, BTreeSet<usize>> = BTreeMap::new();
    for (segment, line) in imported.toolpath.segments.iter().zip(lines) {
        part.segments.push(segment.clone());
        let now = unchecked(&verify(&part, &report.contracts));
        of_value.retain(|key, _| now.contains_key(key));
        for (key, count) in &now {
            if before.get(key).is_none_or(|old| count > old) {
                of_value.entry(key.clone()).or_default().insert(*line);
            }
        }
        before = now;
    }
    for ((rule, _), lines) in of_value {
        found.entry(rule).or_default().extend(lines);
    }
    found
}

/// As `dry review-gcode` judges with a profile of these limits, which may name a firmware.
fn review(program: &str, limits: &Profile, flavor: Option<&str>) -> Value {
    let mut profile = limits.clone();
    profile.firmware.flavor = flavor.map(str::to_string);
    let params = profile.gcode_import_params();
    let Ok(mut imported) = import_gcode_reader_with_map(program.as_bytes(), &params) else {
        return Value::Null;
    };
    imported.read_as(profile.stated_flavor());
    let report = imported.verify(&profile.contracts());
    let severities: BTreeSet<_> = (report.findings.iter())
        .map(|f| (&f.rule, format!("{:?}", f.severity).to_lowercase()))
        .collect();
    let mut findings: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for finding in report.findings.iter().filter(|f| f.rule != "not-checked") {
        let line = finding
            .segment
            .map_or(0, |n| imported.segment_source_lines[n]);
        findings.entry(&finding.rule).or_default().insert(line);
    }
    let unchecked = unchecked_lines(&imported, &report);
    json!({ "findings": findings, "unchecked": unchecked, "severities": severities })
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
    let mut input = std::io::stdin().lock().lines();
    let limits = Profile::from_json(&input.next().unwrap().unwrap()).expect("the limits are valid");
    for line in input {
        let (wanted, reviewed, program): (bool, bool, String) =
            serde_json::from_str(&line.unwrap()).unwrap();
        let imports = FLAVORS.map(|flavor| import(&program, flavor));
        let mut answers = imports.each_ref().map(claims);
        for named in 1..answers.len() {
            if answers[named] == answers[0] {
                answers[named] = Value::Null;
            }
        }
        let mut reviews = FLAVORS.map(|flavor| match reviewed {
            true => review(&program, &limits, flavor),
            false => Value::Null,
        });
        for named in 1..reviews.len() {
            if reviews[named] == reviews[0] {
                reviews[named] = Value::Null;
            }
        }
        let mut rewrites = [const { Value::Null }; 4];
        for (named, import) in imports.iter().enumerate().filter(|_| wanted) {
            if let (Ok(imported), true) = (import, named == 0 || *import != imports[0]) {
                let texts = MODES.map(|mode| {
                    let texts = [false, true].map(|absolute_e| rewrite(imported, mode, absolute_e));
                    (mode.0.to_string(), json!(texts))
                });
                let all = Value::Object(Map::from_iter(texts));
                if named == 0 || all != rewrites[0] {
                    rewrites[named] = all;
                }
            }
        }
        let answer = json!({ "imports": answers, "reviews": reviews, "rewrites": rewrites });
        writeln!(out, "{answer}").unwrap();
        out.flush().unwrap();
    }
}
