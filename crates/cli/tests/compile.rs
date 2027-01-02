//! `dry compile`: a design and a profile become a complete file for a printer.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROFILE: &str = "conformance/stage1/klipper.profile.json";
const SQUARE: &str = "conformance/gcode/square.json";

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// An empty folder of this test.
fn folder(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("compile-{test}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn compile(design: &Path, profile: &Path, out: &Path, more: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dry"))
        .arg("compile")
        .arg(design)
        .arg("--profile")
        .arg(profile)
        .arg("-o")
        .arg(out)
        .args(more)
        .output()
        .unwrap()
}

#[test]
fn compile_writes_a_file_from_a_design() {
    let dir = folder("design");
    let (out, facts, ir) = (dir.join("o.gcode"), dir.join("f.json"), dir.join("ir.json"));
    let more = [
        "--facts",
        facts.to_str().unwrap(),
        "--ir",
        ir.to_str().unwrap(),
    ];
    let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &more);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{said}");
    let text = read(&out);
    assert!(text.lines().any(|line| line == "M83") && text.ends_with("M84\n"));

    let facts: Value = serde_json::from_str(&read(&facts)).unwrap();
    assert!((facts["filament_mm"].as_f64().unwrap() - 1.996).abs() < 0.001);
    assert_eq!(facts["printed_length_mm"], 40.0);
    let extents = json!({"x": [0.0, 10.0], "y": [0.0, 10.0], "z": [0.2, 0.2]});
    assert_eq!(facts["extents"], extents);
    let lines: Vec<_> = text.lines().collect();
    let [first, last] = [0, 1].map(|n| facts["design_lines"][n].as_u64().unwrap() as usize);
    assert_eq!(lines[first - 2], "; design motion, written by Dry");
    assert_eq!(lines[last], "; end of design motion");

    let fixture: Value = serde_json::from_str(&read(&repo(SQUARE))).unwrap();
    let ir: Value = serde_json::from_str(&read(&ir)).unwrap();
    assert_eq!(ir["segments"].as_array().unwrap().len(), 5);
    let pushed = [&ir, &fixture["ir"]].map(|ir| ir["segments"][1]["filament"].as_f64().unwrap());
    assert!((pushed[0] - pushed[1]).abs() < 1e-12, "{pushed:?}");
}

#[test]
fn compile_takes_a_bare_design_and_the_filament_of_the_profile() {
    let dir = folder("bare");
    let fixture: Value = serde_json::from_str(&read(&repo(SQUARE))).unwrap();
    let design = dir.join("design.json");
    std::fs::write(&design, json!({"ops": fixture["l1"]["ops"]}).to_string()).unwrap();
    let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
    profile["material"]["filament_diameter"] = json!(3.5);
    let thick = dir.join("profile.json");
    std::fs::write(&thick, profile.to_string()).unwrap();
    let (out, facts) = (dir.join("o.gcode"), dir.join("f.json"));
    let run = compile(&design, &thick, &out, &["--facts", facts.to_str().unwrap()]);
    assert!(run.status.success());
    let facts: Value = serde_json::from_str(&read(&facts)).unwrap();
    // Twice the diameter of the other test, so a quarter of the length.
    assert!((facts["filament_mm"].as_f64().unwrap() - 1.996 / 4.0).abs() < 0.001);
}

#[test]
fn compile_refuses_an_ir_file_kindly() {
    let dir = folder("ir");
    let fixture: Value = serde_json::from_str(&read(&repo(SQUARE))).unwrap();
    let (ir, out) = (dir.join("ir.json"), dir.join("o.gcode"));
    std::fs::write(&ir, fixture["ir"].to_string()).unwrap();
    let run = compile(&ir, &repo(PROFILE), &out, &[]);
    assert_eq!(run.status.code(), Some(2));
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(said.contains("dry emit"), "{said}");
    assert!(!out.exists());
}

#[test]
fn a_refused_file_is_not_written_and_says_what_to_do() {
    let dir = folder("refused");
    let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
    profile["firmware"]["flavor"] = json!("klipper");
    profile["start_gcode"] = json!("START_PRINT BED=60");
    let (macros, out) = (dir.join("profile.json"), dir.join("o.gcode"));
    std::fs::write(&macros, profile.to_string()).unwrap();
    std::fs::write(&out, "the file of before").unwrap();
    let facts = dir.join("f.json");
    let more = ["--facts", facts.to_str().unwrap()];
    let run = compile(&repo(SQUARE), &macros, &out, &more);
    assert_eq!(run.status.code(), Some(1));
    let said = String::from_utf8_lossy(&run.stderr);
    for words in ["line 6", "a macro may do anything", "plain command"] {
        assert!(said.contains(words), "{words}: {said}");
    }
    assert_eq!(read(&out), "the file of before");
    assert!(!facts.exists());
    let left = std::fs::read_dir(&dir).unwrap().count();
    assert_eq!(left, 2, "only the profile and the old file");
}

#[test]
fn a_program_that_cannot_be_written_leaves_no_side_files() {
    let dir = folder("unwritable");
    let (facts, ir) = (dir.join("f.json"), dir.join("i.json"));
    let more = [
        "--facts",
        facts.to_str().unwrap(),
        "--ir",
        ir.to_str().unwrap(),
    ];
    let run = compile(
        &repo(SQUARE),
        &repo(PROFILE),
        &dir.join("none/o.gcode"),
        &more,
    );
    assert_eq!(run.status.code(), Some(2));
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(!said.contains("warning"), "about no file: {said}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn two_outputs_at_the_same_path_are_a_usage_error() {
    let dir = folder("same");
    let (out, other) = (dir.join("o.gcode"), dir.join("x.json"));
    let [out_again, other, other_again] = [dir.join("./o.gcode"), other.clone(), other]
        .map(|path| path.to_str().unwrap().to_string());
    for more in [
        vec!["--facts", &out_again],
        vec!["--ir", &out_again],
        vec!["--ir", &other, "--facts", &other_again],
    ] {
        let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &more);
        assert_eq!(run.status.code(), Some(2), "{more:?}");
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(said.contains("the same file"), "{said}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}

#[test]
fn what_nothing_heats_is_refused_and_a_design_that_states_its_temperature_is_heated() {
    let dir = folder("cold");
    let cold = repo("spec/examples/profiles/ender3-pla-marlin.json");
    let out = dir.join("o.gcode");
    let run = compile(&repo(SQUARE), &cold, &out, &[]);
    assert_eq!(run.status.code(), Some(1));
    let said = String::from_utf8_lossy(&run.stderr);
    for words in ["nozzle", "in the design", "M109"] {
        assert!(said.contains(words), "{words}: {said}");
    }
    assert!(!out.exists());

    let fixture: Value = serde_json::from_str(&read(&repo(SQUARE))).unwrap();
    let mut ops = fixture["l1"]["ops"].as_array().unwrap().clone();
    ops.insert(0, json!({"op": "temperature", "nozzle": 205.0}));
    ops.insert(1, json!({"op": "fan", "speed": 0.5}));
    let design = dir.join("design.json");
    std::fs::write(&design, json!({ "ops": ops }).to_string()).unwrap();
    let run = compile(&design, &cold, &out, &[]);
    assert_eq!(run.status.code(), Some(0));
    assert!(run.stderr.is_empty());
    let text = read(&out);
    let at = |line: &str| text.lines().position(|l| l == line).expect(line);
    assert_eq!(at("M109 S205"), at("; design motion, written by Dry") + 1);
    assert_eq!(at("M106 S128"), at("M109 S205") + 1);
}

#[test]
fn a_design_that_goes_cold_before_it_prints_is_refused() {
    let dir = folder("went-cold");
    let (design, out) = (dir.join("design.json"), dir.join("o.gcode"));
    let ops = json!([
        {"op": "temperature", "nozzle": 215},
        {"op": "geometry", "width": 0.45, "height": 0.2},
        {"op": "extruder", "on": false},
        {"op": "move", "x": 100, "y": 100, "z": 0.2},
        {"op": "retract", "distance": 0.8, "speed": 1800},
        {"op": "manual_gcode", "text": "M104 S0"},
        {"op": "temperature", "nozzle": 0},
        {"op": "unretract", "distance": 0.8, "speed": 1800},
        {"op": "extruder", "on": true},
        {"op": "move", "x": 120, "y": 100, "z": 0.2},
    ]);
    std::fs::write(&design, json!({ "ops": ops }).to_string()).unwrap();
    let run = compile(&design, &repo(PROFILE), &out, &[]);
    assert_eq!(run.status.code(), Some(1));
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(said.contains("`M104 S0`"), "{said}");
    assert!(!out.exists());
}
