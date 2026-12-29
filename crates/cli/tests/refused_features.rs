//! Features with known wrong output refuse to run (#386): every CLI route to one exits non-zero, writes
//! nothing, and says what is wrong and what to use instead. What works beside them still does.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dry(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dry"))
        .args(args)
        .output()
        .unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn stdout_of(args: &[&str]) -> String {
    let out = dry(args);
    assert!(out.status.success(), "{args:?}: {}", stderr(&out));
    String::from_utf8(out.stdout).unwrap()
}

/// A folder of its own, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dry-refused-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_string()
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `args` fail with `says` in the message, print nothing, and leave an existing `-o` file as it was.
fn assert_refused(args: &[&str], says: &[&str]) {
    let dir = Dir::new();
    let program = dir.file("program", "previous program\n");
    let to_file = [args, &["-o", &program]].concat();
    for args in [args, &to_file] {
        let out = dry(args);
        assert!(!out.status.success(), "{args:?} must fail");
        assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");
        for expected in says {
            assert!(
                stderr(&out).contains(expected),
                "{args:?} does not say {expected:?}: {}",
                stderr(&out)
            );
        }
    }
    assert_eq!(
        std::fs::read_to_string(&program).unwrap(),
        "previous program\n"
    );
    assert_eq!(
        std::fs::read_dir(&dir.0).unwrap().count(),
        1,
        "{args:?} left another file"
    );
}

// --- rewrite-gcode on CNC programs ----------------------------------------------------------------

/// Two passes at Z-1. `max` cut both at Z-0.6: `G1 X20` became `G1 Z-0.6`, `G1 X20`, `G1 Z-1`.
const MILL: &str = "G21 G90 G17\nM3 S8000\nG0 X0 Y0 Z5\nG1 Z-1 F300\nG1 X20 Y0\nG1 X20 Y20\n\
                    G0 Z5\nG0 X30 Y0\nG1 Z-1 F300\nG1 X50 Y0\nG0 Z5\nM5\nM30\n";

/// The same moves without anything that says what machine they are for.
const UNCLEAR: &str = "G21\nG90\nG0 X0 Y0 Z5\nG1 Z-1 F300\nG1 X20 Y0\nG1 X20 Y20\nG0 Z5\n";

/// The routes that raise moves without extrusion.
const LIFTING: [&[&str]; 2] = [&["--mode", "max"], &["--optimize", "--reorder-travel"]];
const OTHERS: [&[&str]; 5] = [
    &[],
    &["--mode", "safe"],
    &["--mode", "balanced"],
    &["--optimize"],
    &["--reorder-travel"],
];

fn rewrite<'a>(file: &'a str, flags: &[&'a str]) -> Vec<&'a str> {
    [&["rewrite-gcode", file], flags].concat()
}

#[test]
fn rewrite_refuses_to_lift_the_cuts_of_a_cnc_program() {
    let dir = Dir::new();
    let mill = dir.file("mill.nc", MILL);
    for flags in LIFTING {
        assert_refused(
            &rewrite(&mill, flags),
            &[
                "CNC program",
                "line 2",
                "M3",
                "0.4 mm",
                "#382",
                "--mode safe",
            ],
        );
    }
    let report = dir.path("out.nc");
    let out = dry(&[
        "rewrite-gcode",
        &mill,
        "--mode",
        "max",
        "--json",
        "--out",
        &report,
    ]);
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(!Path::new(&report).exists());
}

#[test]
fn every_cnc_program_of_the_corpus_is_refused_by_the_lifting_modes_only() {
    let mut programs = 0;
    for entry in std::fs::read_dir(repo().join("conformance/cnc-rewrite")).unwrap() {
        let path = entry.unwrap().path();
        let path = path.to_str().unwrap();
        if !path.ends_with(".ngc") || path.ends_with(".safe.ngc") {
            continue;
        }
        programs += 1;
        for flags in LIFTING {
            let out = dry(&rewrite(path, flags));
            assert!(!out.status.success(), "{path} {flags:?}");
            assert!(stderr(&out).contains("CNC program"), "{}", stderr(&out));
        }
        // `balanced` only slows down moves that extrude, so on a mill it is `safe`.
        let safe = stdout_of(&rewrite(path, &["--mode", "safe"]));
        assert_eq!(stdout_of(&rewrite(path, &["--mode", "balanced"])), safe);
        assert_eq!(stdout_of(&rewrite(path, &["--optimize"])), safe);
    }
    assert_eq!(programs, 16);
}

#[test]
fn a_profile_without_an_extruder_makes_a_program_cnc() {
    let dir = Dir::new();
    let file = dir.file("moves.nc", UNCLEAR);
    for flavor in ["rs274", "grbl", "haas"] {
        let profile = dir.file(
            "profile.json",
            &format!(r#"{{"version": 1, "firmware": {{"flavor": "{flavor}"}}}}"#),
        );
        for flags in LIFTING {
            let args = [&rewrite(&file, flags)[..], &["--profile", &profile]].concat();
            assert_refused(&args, &["CNC program", "profile", "--mode safe"]);
        }
        let args = [
            &rewrite(&file, &["--mode", "safe"])[..],
            &["--profile", &profile],
        ]
        .concat();
        stdout_of(&args);
    }
}

#[test]
fn a_program_that_could_be_either_is_rewritten_with_a_warning() {
    let dir = Dir::new();
    let file = dir.file("moves.gcode", UNCLEAR);
    for flags in LIFTING {
        let out = dry(&rewrite(&file, flags));
        assert!(out.status.success(), "{}", stderr(&out));
        for expected in ["cannot tell", "0.4 mm", "--mode safe"] {
            assert!(stderr(&out).contains(expected), "{}", stderr(&out));
        }
    }
    for flags in OTHERS {
        let out = dry(&rewrite(&file, flags));
        assert!(out.status.success() && !stderr(&out).contains("cannot tell"));
    }
}

/// With a printer's profile nothing is refused, but a file that does not print is warned about.
#[test]
fn a_printer_profile_keeps_a_file_without_extrusion_from_being_refused() {
    let dir = Dir::new();
    let travels = "G28\nM106 S255\nG1 X10 Y10 Z5 F3000\nG1 X60 Y10\nM5\n";
    let file = dir.file("travels.gcode", travels);
    let mill = dir.file("mill.nc", MILL);
    // Mills run printer firmware too, and nothing in this one says what it is.
    let cuts = "G21 G90\nM106 S255\nG0 X0 Y0 Z5\nG1 Z-1 F300\nG1 X20 Y0\n";
    let cuts = dir.file("cuts.nc", cuts);
    for flavor in ["marlin", "klipper", "duet"] {
        let profile = dir.file(
            "profile.json",
            &format!(r#"{{"version": 1, "firmware": {{"flavor": "{flavor}"}}}}"#),
        );
        for flags in LIFTING {
            for file in [&file, &mill, &cuts] {
                let args = [&rewrite(file, flags)[..], &["--profile", &profile]].concat();
                let out = dry(&args);
                assert!(out.status.success(), "{args:?}: {}", stderr(&out));
                assert!(stderr(&out).contains("cannot tell"), "{}", stderr(&out));
            }
        }
    }
    // A profile that names no firmware says nothing.
    let profile = dir.file("profile.json", r#"{"version": 1}"#);
    let args = [&rewrite(&mill, LIFTING[0])[..], &["--profile", &profile]].concat();
    assert_refused(&args, &["CNC program", "--mode safe"]);
}

/// Every printer program in the repository: slicer corpus, examples, and the G-code of the gallery and
/// of the generated fixtures.
fn printer_programs(dir: &Dir) -> Vec<String> {
    let mut files = Vec::new();
    for folder in [
        "conformance/slicer-corpus",
        "examples",
        "conformance/reports/compare",
    ] {
        for entry in std::fs::read_dir(repo().join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "gcode") {
                files.push(path.to_str().unwrap().to_string());
            }
        }
    }
    for folder in ["gallery", "gcode", "roundtrip"] {
        for entry in std::fs::read_dir(repo().join("conformance").join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let doc: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let text = ["expected", "expected_gcode", "gcode"]
                .iter()
                .find_map(|key| match &doc[key] {
                    serde_json::Value::String(text) => Some(text.clone()),
                    serde_json::Value::Array(lines) => Some(
                        lines
                            .iter()
                            .map(|line| line.as_str().unwrap())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{} has no G-code", path.display()));
            let name = format!(
                "{folder}-{}.gcode",
                path.file_stem().unwrap().to_str().unwrap()
            );
            files.push(dir.file(&name, &(text + "\n")));
        }
    }
    files
}

#[test]
fn no_printer_program_is_refused_or_called_unclear_in_any_mode() {
    let dir = Dir::new();
    let files = printer_programs(&dir);
    assert!(files.len() > 50, "only {} programs", files.len());
    for file in &files {
        for flags in LIFTING.iter().chain(&OTHERS) {
            let out = dry(&rewrite(file, flags));
            assert!(out.status.success(), "{file} {flags:?}: {}", stderr(&out));
            assert!(
                !stderr(&out).contains("cannot tell"),
                "{file} {flags:?}: {}",
                stderr(&out)
            );
        }
    }
}

/// `optimize` sees only the moves of an imported program, not its spindle commands.
#[test]
fn optimize_warns_before_it_lifts_a_toolpath_that_deposits_nothing() {
    let dir = Dir::new();
    let mill = dir.file("mill.nc", MILL);
    let ir = dir.path("mill.json");
    stdout_of(&["import-gcode", &mill, "-o", &ir]);
    let out = dry(&["optimize", "--reorder-travel", &ir]);
    assert!(out.status.success());
    assert!(
        stderr(&out).contains("deposits nothing"),
        "{}",
        stderr(&out)
    );
    let square = repo().join("conformance/gcode/square.json");
    for args in [
        &["optimize", &ir][..],
        &["optimize", "--reorder-travel", square.to_str().unwrap()],
    ] {
        let out = dry(args);
        assert!(out.status.success() && !stderr(&out).contains("deposits nothing"));
    }
}

#[cfg(feature = "moonraker")]
#[test]
fn upload_refuses_to_lift_the_cuts_of_a_cnc_program() {
    let dir = Dir::new();
    let mill = dir.file("mill.nc", MILL);
    let out = Command::new(env!("CARGO_BIN_EXE_dry"))
        // Nothing listens there, so an attempt to connect would be another error.
        .args([
            "upload",
            &mill,
            "--moonraker",
            "http://127.0.0.1:1",
            "--rewrite",
            "max",
        ])
        .env(
            "DRY_LICENSE",
            include_str!("../../license/tests/fixtures/js-signed-team.token").trim(),
        )
        .env("DRY_LICENSE_ALLOW_TEST_KEY", "1")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("CNC program"), "{}", stderr(&out));
}

// --- lathe ----------------------------------------------------------------------------------------

/// `lathe-turning` with its defaults gave `G0 X23.1`, `G0 Z-45`: the cut itself as a rapid.
#[test]
fn the_lathe_generators_refuse() {
    for command in ["lathe-turning", "lathe-facing"] {
        assert_refused(
            &["generate", command],
            &["disabled", "rapid", "#386", "CAM"],
        );
    }
}

// --- pocket ---------------------------------------------------------------------------------------

/// A 6 mm tool in a 20 mm square: the helix went to X0, 3 mm past the X3 where its edge is at the wall.
const POCKET: [&str; 18] = [
    "generate",
    "pocket",
    "--shape",
    "rect",
    "--x",
    "0",
    "--y",
    "0",
    "--width",
    "20",
    "--height",
    "20",
    "--cut-mode",
    "profile",
    "--tool-diameter",
    "6",
    "--depth",
    "2",
];

#[test]
fn helical_pocket_entry_refuses_and_plain_entry_works() {
    assert_refused(
        &[&POCKET[..], &["--helical-entry", "true"]].concat(),
        &["helical", "wall", "#386", "plain"],
    );
    let plain = stdout_of(&POCKET);
    assert_eq!(
        stdout_of(&[&POCKET[..], &["--helical-entry", "false"]].concat()),
        plain
    );
    let dir = Dir::new();
    let ir = dir.file("pocket.json", &plain);
    let program = stdout_of(&["emit", &ir, "--format", "rs274"]);
    assert!(program.contains("G1 F100 Z-2"), "{program}");
    assert!(!program.contains("X0"), "{program}");
}

/// `optimize --reorder-travel` splits off the last 0.3 mm of a ring (coasting), but the tool still goes to
/// its end: `G1 Y3.3`, then `G1 Y3`.
#[test]
fn optimize_reorder_travel_cuts_every_point_of_a_pocket() {
    let dir = Dir::new();
    let shapes: [&[&str]; 2] = [
        &[
            "--shape", "rect", "--x", "0", "--y", "0", "--width", "40", "--height", "40",
        ],
        &[
            "--shape", "circle", "--cx", "0", "--cy", "0", "--radius", "20",
        ],
    ];
    for shape in shapes {
        for mode in ["pocket", "profile"] {
            let options = [
                "--cut-mode",
                mode,
                "--tool-diameter",
                "6",
                "--depth",
                "4",
                "--depth-per-pass",
                "2",
            ];
            let pocket = stdout_of(&[&["generate", "pocket"], shape, &options].concat());
            let before = dir.file("pocket.json", &pocket);
            let after = dir.path("optimized.json");
            stdout_of(&["optimize", &before, "--reorder-travel", "-o", &after]);
            let after = cut_ends(&stdout_of(&["emit", &after, "--format", "rs274"]));
            let before = cut_ends(&stdout_of(&["emit", &before, "--format", "rs274"]));
            let mut rest = after.iter();
            assert!(!before.is_empty());
            for point in &before {
                assert!(
                    rest.any(|p| p == point),
                    "{shape:?} {mode}: {point:?} is lost"
                );
            }
        }
    }
}

/// Where each feed move of an emitted program ends.
fn cut_ends(program: &str) -> Vec<[String; 3]> {
    let mut at = [const { String::new() }; 3];
    let mut ends = Vec::new();
    for line in program.lines() {
        for word in line.split(' ') {
            if let Some(axis) = ["X", "Y", "Z"]
                .iter()
                .position(|axis| word.starts_with(axis))
            {
                at[axis] = word.to_string();
            }
        }
        if ["G1 ", "G2 ", "G3 "].iter().any(|g| line.starts_with(g)) {
            ends.push(at.clone());
        }
    }
    ends
}

// --- 5-axis ---------------------------------------------------------------------------------------

/// The tool tilted by 36.87 degrees towards +X at X10 Y0 Z5. B/C put the machine at X11 Z-2 with B36.87,
/// where the tip is at X7.6 Z-8.2 of the part; A/C tilts the tool towards Y instead of X. A/B gets this one
/// right, but writes the opposite sign for a tilt towards Y.
const TILTED: &str = r#"{"version": 0, "segments": [{"start": [10, 0, 5], "end": [10, 20, 5],
    "travel": false, "speed": 1000, "length": 20, "volume": 0, "filament": 0, "kind": "line",
    "centre": null, "clockwise": false, "orientation": [0.6, 0, 0.8]}]}"#;

#[test]
fn rotary_output_refuses_in_every_gcode_format() {
    let dir = Dir::new();
    let ir = dir.file("tilted.json", TILTED);
    let says = ["5-axis", "disabled", "wrong", "#386", "3-axis"];
    // B/C is the model when none is named.
    assert_refused(&["emit", &ir, "--five-axis"], &says);
    for format in ["gcode", "rs274", "grbl", "siemens", "heidenhain", "haas"] {
        for axes in ["bc", "ac", "ab"] {
            assert_refused(
                &[
                    "emit",
                    &ir,
                    "--five-axis",
                    "--format",
                    format,
                    "--rotary-axes",
                    axes,
                ],
                &says,
            );
        }
    }
    for axes in ["ac", "ab"] {
        let profile = dir.file(
            "profile.json",
            &format!(r#"{{"version": 1, "machine": {{"five_axis": "{axes}"}}}}"#),
        );
        assert_refused(&["emit", &ir, "--five-axis", "--profile", &profile], &says);
    }
    let step_nc = dir.path("intent.xml");
    assert_refused(&["emit", &ir, "--five-axis", "--step-nc", &step_nc], &says);
    assert!(!Path::new(&step_nc).exists());
    let out = dry(&["emit", &ir, "--five-axis"]);
    assert_eq!(
        stderr(&out).matches("error:").count(),
        1,
        "{}",
        stderr(&out)
    );
}

#[test]
fn output_without_rotary_words_still_works() {
    let dir = Dir::new();
    let ir = dir.file("tilted.json", TILTED);
    // 3-axis output, with or without a rotary model named or in the profile.
    let profile = dir.file(
        "profile.json",
        r#"{"version": 1, "machine": {"five_axis": "bc"}}"#,
    );
    let planar = stdout_of(&["emit", &ir]);
    assert!(planar.contains("X10 Y20 Z5"), "{planar}");
    assert_eq!(stdout_of(&["emit", &ir, "--rotary-axes", "ab"]), planar);
    assert_eq!(stdout_of(&["emit", &ir, "--profile", &profile]), planar);
    // The outputs that carry the tool direction or KUKA angles instead of rotary words.
    for format in ["robot-krl", "apt"] {
        stdout_of(&["emit", &ir, "--five-axis", "--format", format]);
    }
}
