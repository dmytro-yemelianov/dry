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
    // Verify's warnings about the corners of the square under this profile, its count, and nothing else.
    let said = String::from_utf8_lossy(&run.stderr);
    let mut corners = 0;
    for line in said.lines().filter(|line| !line.is_empty()) {
        if line.trim_start().starts_with("[Warning] junction-velocity") {
            corners += 1;
        } else {
            let summary = line.starts_with("verify: ") && line.contains(" 0 error(s)");
            assert!(summary, "{said}");
        }
    }
    assert_eq!(corners, 3, "{said}");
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

fn square_ops() -> Vec<Value> {
    let fixture: Value = serde_json::from_str(&read(&repo(SQUARE))).unwrap();
    fixture["l1"]["ops"].as_array().unwrap().clone()
}

fn design_of(dir: &Path, ops: &[Value]) -> PathBuf {
    let path = dir.join("design.json");
    std::fs::write(&path, json!({ "ops": ops }).to_string()).unwrap();
    path
}

/// The square, moved to X 400: beyond the 350 mm of the stage-1 machine.
fn square_outside(dir: &Path) -> PathBuf {
    let mut ops = square_ops();
    for op in &mut ops {
        if let Some(x) = op.get("x").and_then(Value::as_f64) {
            op["x"] = json!(x + 400.0);
        }
    }
    design_of(dir, &ops)
}

#[test]
fn compile_refuses_a_design_outside_the_build_volume() {
    let dir = folder("bounds");
    let design = square_outside(&dir);
    let (out, facts, ir) = (dir.join("o.gcode"), dir.join("f.json"), dir.join("i.json"));
    let more = [
        "--facts",
        facts.to_str().unwrap(),
        "--ir",
        ir.to_str().unwrap(),
    ];
    for flavor in ["klipper", "marlin", "duet"] {
        let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
        profile["firmware"]["flavor"] = json!(flavor);
        if flavor == "duet" {
            profile["start_gcode"] = json!(["T0", "G28", "M140 S60", "M109 S220", "M190 S60"]);
        }
        let path = dir.join("profile.json");
        std::fs::write(&path, profile.to_string()).unwrap();
        let run = compile(&design, &path, &out, &more);
        let said = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(1), "{flavor}: {said}");
        assert!(said.contains("[Error] bounds seg "), "{flavor}: {said}");
        assert!(said.contains("error(s); 5 segment(s) inspected"), "{said}");
        assert!(run.stdout.is_empty(), "{flavor}");
        assert!(!out.exists() && !facts.exists() && !ir.exists(), "{flavor}");
    }
}

#[test]
fn compile_refuses_a_design_without_moves() {
    let dir = folder("no-moves");
    let design = design_of(&dir, &square_ops()[..2]);
    let out = dir.join("o.gcode");
    let run = compile(&design, &repo(PROFILE), &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(said.contains("no move that prints"), "{said}");
    assert!(!out.exists());
}

#[test]
fn a_failed_compile_leaves_the_old_file() {
    let dir = folder("old-file");
    let design = square_outside(&dir);
    let out = dir.join("o.gcode");
    std::fs::write(&out, "old").unwrap();
    let run = compile(&design, &repo(PROFILE), &out, &[]);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(read(&out), "old");
    assert!(!dir.join("o.gcode.dry-partial").exists());
}

#[test]
fn compile_states_the_facts() {
    let dir = folder("facts");
    let (out, facts, ir) = (dir.join("o.gcode"), dir.join("f.json"), dir.join("i.json"));
    let more = [
        "--facts",
        facts.to_str().unwrap(),
        "--ir",
        ir.to_str().unwrap(),
    ];
    let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &more);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        format!(
            "printed length: 40.000 mm\n\
             filament: 1.996 mm\n\
             time: 2.400 s\n\
             extent: X 0.000 to 10.000, Y 0.000 to 10.000, Z 0.200 to 0.200 mm\n\
             picture: {}\n",
            dir.join("o.svg").display()
        )
    );

    let simulated = Command::new(env!("CARGO_BIN_EXE_dry"))
        .arg("simulate")
        .arg(&ir)
        .arg("--json")
        .output()
        .unwrap();
    let simulated: Value = serde_json::from_slice(&simulated.stdout).unwrap();
    let facts: Value = serde_json::from_str(&read(&facts)).unwrap();
    assert_eq!(facts["time_s"], simulated["total_time_s"]);
    assert!(facts["time_s"].as_f64().unwrap() > 0.0);
}

#[test]
fn outputs_that_differ_only_in_case_are_refused() {
    let dir = folder("case");
    let (out, ir) = (dir.join("same.out"), dir.join("SAME.out"));
    let run = compile(
        &repo(SQUARE),
        &repo(PROFILE),
        &out,
        &["--ir", ir.to_str().unwrap()],
    );
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(2), "{said}");
    assert!(said.contains("the same file"), "{said}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn a_temperature_after_the_last_move_is_named() {
    let dir = folder("trailing");
    let out = dir.join("o.gcode");
    let cooling = [
        json!({"op": "fan", "speed": 0}),
        json!({"op": "temperature", "nozzle": 0}),
    ];
    let mut ops = square_ops();
    ops.extend(cooling.clone());
    // A move to where the head stands is no move.
    ops.push(json!({"op": "move", "x": 0.0, "y": 0.0, "z": 0.2}));
    let run = compile(&design_of(&dir, &ops), &repo(PROFILE), &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{said}");
    let lines: Vec<_> = said.lines().collect();
    assert_eq!(lines.len(), 2, "{said}");
    // Each is found by its place in `ops`: behind the seven operations of the square.
    let named = ["ops[7], `fan` 0", "ops[8], `temperature` 0"];
    for (line, words) in lines.iter().zip(named) {
        assert!(line.contains(words), "{words}: {said}");
        assert!(line.contains("not written"), "{said}");
    }

    for behind in [
        vec![
            json!({"op": "extruder", "on": false}),
            json!({"op": "move", "z": 1.2}),
        ],
        vec![json!({"op": "dwell", "seconds": 1.0})],
        vec![json!({"op": "manual_gcode", "text": "; done"})],
    ] {
        let mut ops = square_ops();
        ops.extend(cooling.clone());
        ops.extend(behind.clone());
        let run = compile(&design_of(&dir, &ops), &repo(PROFILE), &out, &[]);
        let said = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{said}");
        assert!(!said.contains("not written"), "{behind:?}: {said}");
        assert!(read(&out).lines().any(|line| line == "M104 S0"));
    }
}

#[test]
fn a_design_that_leaves_heating_to_the_start_passes() {
    let dir = folder("start-heats");
    let out = dir.join("o.gcode");
    let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{said}");
    assert!(run.stderr.is_empty(), "{said}");

    // The start is what is in effect, so one that heats too little is not enough.
    let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
    profile["start_gcode"] = json!(["G28", "M109 S180"]);
    let (cool, out) = (dir.join("profile.json"), dir.join("cool.gcode"));
    std::fs::write(&cool, profile.to_string()).unwrap();
    let run = compile(&repo(SQUARE), &cool, &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(said.contains("cold-extrusion"), "{said}");
    assert!(said.contains("temperature 180 (< 190"), "{said}");
    assert!(!out.exists());
}

#[test]
fn a_warning_is_printed_and_the_file_is_written() {
    let dir = folder("warning");
    let mut ops = square_ops();
    ops.push(json!({"op": "extruder", "on": false}));
    // Further than the 2 mm that the profile allows without a retraction.
    ops.push(json!({"op": "move", "x": 20.0, "y": 20.0}));
    let out = dir.join("o.gcode");
    let run = compile(&design_of(&dir, &ops), &repo(PROFILE), &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{said}");
    assert!(
        said.contains("[Warning] travel-without-retraction"),
        "{said}"
    );
    assert!(said.contains("1 finding(s), 0 error(s)"), "{said}");
    assert!(!String::from_utf8_lossy(&run.stdout).contains("Warning"));
    assert!(out.exists());
}

/// The drawn moves of the view from above: the class and the number of points of each.
fn drawn(svg: &str) -> Vec<(String, usize)> {
    let above = svg.split_once("<g id=\"above\"").expect("a view").1;
    let above = above.split_once("</g>").unwrap().0;
    above
        .lines()
        .filter_map(|line| line.strip_prefix("<polyline class=\""))
        .map(|line| {
            let (class, rest) = line.split_once('"').unwrap();
            let points = rest.split_once("points=\"").unwrap().1;
            let points = points.split_once('"').unwrap().0;
            (class.to_string(), points.split(' ').count())
        })
        .collect()
}

fn solid(svg: &str) -> Vec<(String, usize)> {
    let mut drawn = drawn(svg);
    drawn.retain(|(class, _)| class == "print");
    drawn
}

#[test]
fn compile_draws_a_picture_next_to_the_file() {
    let dir = folder("picture");
    for flavor in ["klipper", "marlin", "duet"] {
        let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
        profile["firmware"]["flavor"] = json!(flavor);
        if flavor == "duet" {
            profile["start_gcode"] = json!(["T0", "G28", "M140 S60", "M109 S220", "M190 S60"]);
        }
        let path = dir.join("profile.json");
        std::fs::write(&path, profile.to_string()).unwrap();
        // OUT without an extension gets one.
        for (name, picture) in [("o.gcode", "o.svg"), ("bare", "bare.svg")] {
            let (out, ir) = (dir.join(name), dir.join("i.json"));
            let run = compile(&repo(SQUARE), &path, &out, &["--ir", ir.to_str().unwrap()]);
            let said = String::from_utf8_lossy(&run.stderr);
            assert_eq!(run.status.code(), Some(0), "{flavor}: {said}");
            let ir: Value = serde_json::from_str(&read(&ir)).unwrap();
            let printing = ir["segments"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|s| s["filament"].as_f64().unwrap() > 0.0 && s["start"] != s["end"])
                .count();
            assert_eq!(printing, 4);
            let svg = read(&dir.join(picture));
            assert_eq!(solid(&svg).len(), printing, "{flavor}: {svg}");
        }
    }
    assert!(!std::fs::read_dir(&dir).unwrap().any(|file| file
        .unwrap()
        .path()
        .to_str()
        .unwrap()
        .contains("partial")));
}

#[test]
fn the_picture_goes_where_it_is_asked_and_is_the_same_each_time() {
    let dir = folder("picture-path");
    let (out, one, two) = (dir.join("o.gcode"), dir.join("one.svg"), dir.join("two"));
    for picture in [&one, &two] {
        let more = ["--picture", picture.to_str().unwrap()];
        let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &more);
        assert_eq!(run.status.code(), Some(0));
    }
    assert_eq!(read(&one), read(&two));
    assert!(!dir.join("o.svg").exists());
}

#[test]
fn no_picture_when_asked() {
    let dir = folder("no-picture");
    let out = dir.join("o.gcode");
    let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &["--no-picture"]);
    assert_eq!(run.status.code(), Some(0));
    assert!(out.exists() && !dir.join("o.svg").exists());

    let picture = dir.join("p.svg");
    let more = ["--no-picture", "--picture", picture.to_str().unwrap()];
    let run = compile(&repo(SQUARE), &repo(PROFILE), &dir.join("q.gcode"), &more);
    assert_eq!(run.status.code(), Some(2));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

    // Without a picture, OUT may end in svg.
    let out = dir.join("part.svg");
    let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &["--no-picture"]);
    assert_eq!(run.status.code(), Some(0));
    assert!(read(&out).ends_with("M84\n"));
}

#[test]
fn the_picture_of_arcs_is_round() {
    let dir = folder("picture-arcs");
    let out = dir.join("o.gcode");
    let run = compile(
        &repo("conformance/stage1/arc.json"),
        &repo(PROFILE),
        &out,
        &[],
    );
    assert_eq!(run.status.code(), Some(0));
    let solid = solid(&read(&dir.join("o.svg")));
    assert_eq!(solid.len(), 4, "{solid:?}");
    assert!(solid.iter().all(|(_, points)| *points > 2), "{solid:?}");
}

#[test]
fn a_picture_path_that_is_another_output_is_refused() {
    let dir = folder("picture-same");
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let (ir, facts) = (path("I.json"), path("o.svg"));
    let cases: [(&str, Vec<&str>); 5] = [
        ("part.svg", vec![]),
        ("part.SVG", vec![]),
        ("o.gcode", vec!["--facts", &facts]),
        ("o.gcode", vec!["--picture", "O"]),
        ("o.gcode", vec!["--ir", &ir, "--picture", "I"]),
    ];
    for (out, mut more) in cases {
        let same = match more.last() {
            Some(&"O") => Some(path("O.GCODE")),
            Some(&"I") => Some(path("i.json")),
            _ => None,
        };
        if let Some(same) = &same {
            *more.last_mut().unwrap() = same;
        }
        let run = compile(&repo(SQUARE), &repo(PROFILE), &dir.join(out), &more);
        let said = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(2), "{out} {more:?}: {said}");
        assert!(said.contains("the same file"), "{said}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}

#[test]
fn a_failed_compile_leaves_no_picture() {
    let dir = folder("picture-failed");
    let design = square_outside(&dir);
    let out = dir.join("o.gcode");
    let run = compile(&design, &repo(PROFILE), &out, &[]);
    assert_eq!(run.status.code(), Some(1));
    assert!(!dir.join("o.svg").exists() && !out.exists());

    // A picture of before: another file there ends the run sooner.
    let old = "<!-- drawn by dry compile --> old";
    std::fs::write(dir.join("o.svg"), old).unwrap();
    // Refused by verify, and refused because the file cannot be complete.
    let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
    profile["start_gcode"] = json!("START_PRINT BED=60");
    let macros = dir.join("profile.json");
    std::fs::write(&macros, profile.to_string()).unwrap();
    for (design, profile) in [(design, repo(PROFILE)), (repo(SQUARE), macros)] {
        let run = compile(&design, &profile, &out, &[]);
        assert_eq!(run.status.code(), Some(1));
        assert_eq!(read(&dir.join("o.svg")), old);
        assert!(!dir.join("o.svg.dry-partial").exists());
    }
}

#[test]
fn the_picture_states_the_extents_of_the_facts() {
    let dir = folder("picture-extents");
    // A circle of four arcs of radius 60 about (100, 100), none of which ends where the circle is furthest.
    let at = |quarter: u32| {
        let (sin, cos) = (7.5 + 90.0 * f64::from(quarter)).to_radians().sin_cos();
        (100.0 + 60.0 * cos, 100.0 + 60.0 * sin)
    };
    let mut ops = vec![
        json!({"op": "geometry", "width": 0.45, "height": 0.2}),
        json!({"op": "extruder", "on": false}),
        json!({"op": "move", "x": at(0).0, "y": at(0).1, "z": 0.2}),
        json!({"op": "extruder", "on": true}),
    ];
    ops.extend((1..=4).map(|quarter| {
        let (x, y) = at(quarter);
        json!({"op": "arc", "cx": 100.0, "cy": 100.0, "x": x, "y": y, "z": 0.2, "clockwise": false})
    }));
    let (out, facts) = (dir.join("o.gcode"), dir.join("f.json"));
    let more = ["--facts", facts.to_str().unwrap()];
    let run = compile(&design_of(&dir, &ops), &repo(PROFILE), &out, &more);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{said}");
    let facts: Value = serde_json::from_str(&read(&facts)).unwrap();
    let of = |axis: &str| {
        let [lo, hi] = [0, 1].map(|n| facts["extents"][axis][n].as_f64().unwrap());
        format!("{} {lo:.2} to {hi:.2}", axis.to_uppercase())
    };
    let svg = read(&dir.join("o.svg"));
    let stated: Vec<_> = svg
        .lines()
        .filter_map(|line| line.split_once(">prints ")?.1.strip_suffix(" mm</text>"))
        .collect();
    let wanted = [("x", "y"), ("x", "z")].map(|(a, b)| format!("{}, {}", of(a), of(b)));
    assert_eq!(stated, wanted);
}

#[test]
fn an_output_never_replaces_the_design_or_the_profile() {
    let dir = folder("inputs");
    // Nothing is read before this is refused: neither file is one that could be.
    let (design, profile) = (dir.join("Part.json"), dir.join("Printer.json"));
    std::fs::write(&design, "my design").unwrap();
    std::fs::write(&profile, "my profile").unwrap();
    let out = dir.join("o.gcode");
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    for (input, which) in [("Part.json", "the design"), ("Printer.json", "the profile")] {
        // Also by another way there, and with another case.
        for name in [
            input.to_string(),
            format!("./{input}"),
            input.to_lowercase(),
        ] {
            let same = path(&name);
            for more in [
                vec!["-o", &same],
                vec!["-o", out.to_str().unwrap(), "--ir", &same],
                vec!["-o", out.to_str().unwrap(), "--facts", &same],
                vec!["-o", out.to_str().unwrap(), "--picture", &same],
            ] {
                let run = Command::new(env!("CARGO_BIN_EXE_dry"))
                    .arg("compile")
                    .arg(&design)
                    .arg("--profile")
                    .arg(&profile)
                    .args(&more)
                    .output()
                    .unwrap();
                let said = String::from_utf8_lossy(&run.stderr);
                assert_eq!(run.status.code(), Some(2), "{more:?}: {said}");
                assert!(said.contains(&same) && said.contains(which), "{said}");
                assert_eq!(read(&design), "my design");
                assert_eq!(read(&profile), "my profile");
                assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
            }
        }
    }
    // The default picture of OUT is an output too.
    let design = dir.join("o.svg");
    std::fs::write(&design, "my design").unwrap();
    let run = compile(&design, &profile, &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(2), "{said}");
    assert!(said.contains("the design"), "{said}");
    assert_eq!(read(&design), "my design");
}

#[test]
fn the_default_picture_never_replaces_a_drawing_that_dry_did_not_make() {
    let dir = folder("foreign-picture");
    let (out, svg) = (dir.join("o.gcode"), dir.join("o.svg"));
    std::fs::write(&svg, "<svg>my drawing</svg>").unwrap();
    // Before anything is read: this is no design.
    let nothing = dir.join("none.json");
    for design in [repo(SQUARE), nothing] {
        let run = compile(&design, &repo(PROFILE), &out, &[]);
        let said = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(2), "{said}");
        for words in [svg.to_str().unwrap(), "--picture", "--no-picture"] {
            assert!(said.contains(words), "{words}: {said}");
        }
        assert_eq!(read(&svg), "<svg>my drawing</svg>");
        assert!(!out.exists());
    }
    let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &["--no-picture"]);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(read(&svg), "<svg>my drawing</svg>");

    // Who names the path means it, and the picture says who drew it, so the next one may replace it.
    let named = ["--picture", svg.to_str().unwrap()];
    for more in [&named[..], &[]] {
        let run = compile(&repo(SQUARE), &repo(PROFILE), &out, more);
        let said = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{said}");
        let drawn = read(&svg);
        assert_eq!(drawn.matches("<!-- drawn by dry compile -->").count(), 1);
        std::fs::write(&svg, drawn.replace("class=\"print\"", "class=\"old\"")).unwrap();
    }
    let run = compile(&repo(SQUARE), &repo(PROFILE), &out, &[]);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(solid(&read(&svg)).len(), 4);
}

#[test]
fn the_picture_is_named_on_standard_output() {
    let dir = folder("picture-line");
    let (out, other) = (dir.join("o.gcode"), dir.join("p.svg"));
    let line = |more: &[&str]| {
        let run = compile(&repo(SQUARE), &repo(PROFILE), &out, more);
        assert_eq!(run.status.code(), Some(0));
        let said = String::from_utf8(run.stdout).unwrap();
        let named = said.lines().filter(|line| line.starts_with("picture: "));
        named.map(str::to_string).collect::<Vec<_>>()
    };
    let beside = dir.join("o.svg");
    assert_eq!(line(&[]), [format!("picture: {}", beside.display())]);
    let more = ["--picture", other.to_str().unwrap()];
    assert_eq!(line(&more), [format!("picture: {}", other.display())]);
    assert!(line(&["--no-picture"]).is_empty());
}

#[test]
fn a_design_with_another_filament_than_the_profile_is_named() {
    let dir = folder("two-filaments");
    let (design, out) = (dir.join("design.json"), dir.join("o.gcode"));
    let with = |dia: f64| {
        let params = json!({"print_speed": 1000.0, "travel_speed": 8000.0, "dia": dia});
        let text = json!({"ops": square_ops(), "resolve_params": params}).to_string();
        std::fs::write(&design, text).unwrap();
        let facts = dir.join("f.json");
        let more = ["--facts", facts.to_str().unwrap()];
        let run = compile(&design, &repo(PROFILE), &out, &more);
        let said = String::from_utf8_lossy(&run.stderr).into_owned();
        assert_eq!(run.status.code(), Some(0), "{said}");
        let facts: Value = serde_json::from_str(&read(&facts)).unwrap();
        (said, facts["filament_mm"].as_f64().unwrap())
    };
    let (said, filament) = with(3.5);
    assert_eq!(said.lines().count(), 1, "{said}");
    for words in ["warning: ", "3.5 mm", "1.75 mm", "that of the design"] {
        assert!(said.contains(words), "{words}: {said}");
    }
    assert!((filament - 1.996 / 4.0).abs() < 0.001, "{filament}");
    let (said, filament) = with(1.75);
    assert!(said.is_empty(), "{said}");
    assert!((filament - 1.996).abs() < 0.001, "{filament}");
}

#[test]
fn what_the_reader_of_a_good_file_must_know_is_printed_and_the_file_is_written() {
    let dir = folder("warnings");
    let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
    profile["end_gcode"] = json!("M84");
    let (hot, out) = (dir.join("profile.json"), dir.join("o.gcode"));
    std::fs::write(&hot, profile.to_string()).unwrap();
    let run = compile(&repo("conformance/stage1/arc.json"), &hot, &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{said}");
    let begins = format!("warning: {}: ", hot.display());
    let said: Vec<_> = said
        .lines()
        .map(|line| line.strip_prefix(&begins).expect(line))
        .collect();
    assert_eq!(said.len(), 3, "{said:?}");
    for (said, words) in said.iter().zip(["[gcode_arcs]", "`M104 S0`", "`M140 S0`"]) {
        assert!(said.contains(words), "{words}: {said}");
    }
    assert!(out.exists() && dir.join("o.svg").exists());
}

#[test]
fn a_start_that_homes_nothing_gets_no_file() {
    let dir = folder("not-homed");
    let mut profile: Value = serde_json::from_str(&read(&repo(PROFILE))).unwrap();
    profile["start_gcode"] = json!(["M140 S60", "M109 S220", "M190 S60"]);
    let (lost, out) = (dir.join("profile.json"), dir.join("o.gcode"));
    std::fs::write(&lost, profile.to_string()).unwrap();
    std::fs::write(&out, "the file of before").unwrap();
    let run = compile(&repo(SQUARE), &lost, &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(
        said.contains("X, Y and Z") && said.contains("`G28`"),
        "{said}"
    );
    assert!(run.stdout.is_empty() && read(&out) == "the file of before");
    assert!(!dir.join("o.svg").exists());
}

#[test]
fn a_cold_unretract_leaves_no_file() {
    let dir = folder("cold-prime");
    let out = dir.join("o.gcode");
    let ops = |celsius: u32| {
        [
            json!({"op": "temperature", "nozzle": celsius}),
            json!({"op": "geometry", "width": 0.45, "height": 0.2}),
            json!({"op": "move", "x": 100, "y": 100, "z": 0.2}),
            json!({"op": "unretract", "distance": 0.8, "speed": 1800}),
            json!({"op": "temperature", "nozzle": 220}),
            json!({"op": "extruder", "on": true}),
            json!({"op": "move", "x": 120, "y": 100, "z": 0.2}),
        ]
    };
    // The profile has a minimum of 190.
    let run = compile(&design_of(&dir, &ops(100)), &repo(PROFILE), &out, &[]);
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(said.contains("[Error] cold-extrusion seg 1"), "{said}");
    assert!(said.contains("temperature 100 (< 190"), "{said}");
    assert!(!out.exists() && !dir.join("o.svg").exists());

    let run = compile(&design_of(&dir, &ops(190)), &repo(PROFILE), &out, &[]);
    assert_eq!(run.status.code(), Some(0));
    assert!(out.exists());
}
