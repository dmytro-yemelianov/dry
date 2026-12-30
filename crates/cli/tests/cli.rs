//! End-to-end CLI tests: run the `dry` binary on a conformance fixture and check its output.

use dry_core::{
    import_gcode, parse_gcode_lines, GcodeImportParams, GcodeRecord, SegmentKind, Toolpath,
};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn compare_json_reports_a_time_delta() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/reports/compare");
    let out = Command::new(bin())
        .args([
            "compare",
            dir.join("slow.gcode").to_str().unwrap(),
            dir.join("fast.gcode").to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let delta: Value = serde_json::from_slice(&out.stdout).expect("valid CompareDelta JSON");
    // fast is quicker → after < before on total time.
    assert!(
        delta["time"]["total"]["after"].as_f64().unwrap()
            < delta["time"]["total"]["before"].as_f64().unwrap()
    );
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_dry")
}

/// A committed test-signed license token (team tier) — see `crates/license/tests/fixtures/`.
/// `upload` now refuses to run in evaluation mode, so tests that exercise it need a license.
#[cfg(feature = "moonraker")]
fn team_token() -> &'static str {
    include_str!("../../license/tests/fixtures/js-signed-team.token")
}

fn fixture(corpus: &str, name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../conformance/{corpus}/{name}.json"))
}

/// The `PTP`/`LIN`/`CIRC` lines of a KRL module, in order.
///
/// Counted by prefix rather than by feeding the program to Dry's g-code parser, which is what these
/// tests used to do: a KRL module is not g-code and the parser refuses it outright. What that
/// round-trip demonstrated was only that Dry's emitter and Dry's parser agreed — see
/// `tools/krl_check.sh` for the check that involves a grammar nobody here wrote.
fn krl_motion_lines(program: &str) -> Vec<&str> {
    program
        .lines()
        .filter(|l| l.starts_with("  PTP ") || l.starts_with("  LIN ") || l.starts_with("  CIRC "))
        .collect()
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    use std::io::Read as _;

    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    let mut request = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let read = stream.read(&mut buffer).unwrap();
        if read == 0 {
            break;
        }
        request.extend_from_slice(&buffer[..read]);
        let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };
        let headers = String::from_utf8_lossy(&request[..header_end]);
        let content_length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        if request.len() >= header_end + 4 + content_length {
            break;
        }
    }
    String::from_utf8(request).unwrap()
}

fn write_json_response(stream: &mut std::net::TcpStream, body: &str) {
    use std::io::Write as _;

    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

#[test]
fn printer_search_sends_typed_graph_filters() {
    use std::net::TcpListener;
    use std::thread;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_http_request(&mut stream);
        assert!(request.starts_with("POST /graphql "));
        assert!(request.contains(r#""text":"voron""#));
        assert!(request.contains(r#""firmware":["KLIPPER"]"#));
        assert!(request.contains(r#""material":["ABS"]"#));
        write_json_response(
            &mut stream,
            r#"{"data":{"printers":{"totalCount":1,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"id":"voron","name":"Voron","vendor":"Voron Design","model":"2.4","variant":null,"kind":"PRINTER_CLASS","versions":[]}]}}}"#,
        );
    });

    let out = Command::new(bin())
        .args([
            "printer",
            "search",
            "voron",
            "--firmware",
            "klipper",
            "--material",
            "ABS",
            "--source",
            &format!("http://{address}"),
            "--json",
        ])
        .output()
        .unwrap();
    server.join().unwrap();

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["totalCount"], 1);
    assert_eq!(result["nodes"][0]["id"], "voron");
}

#[test]
fn printer_resolve_downloads_and_hash_verifies_profile() {
    use sha2::{Digest, Sha256};
    use std::net::TcpListener;
    use std::thread;

    let profile = br#"{"version":1,"name":"ABS 0.4"}"#;
    let sha256 = format!("{:x}", Sha256::digest(profile));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let profile_url = format!("http://{address}/profile");
    let graph_body = serde_json::json!({
        "data": {
            "printer": {
                "versions": [{
                    "profiles": [{
                        "id": "abs-0.4",
                        "materialId": "dry:material/abs",
                        "filamentId": null,
                        "processPresetId": "abs",
                        "nozzleDiameterMm": 0.4,
                        "profileUrl": profile_url,
                        "sha256": sha256,
                    }]
                }]
            }
        }
    })
    .to_string();
    let server = thread::spawn(move || {
        let (mut graph_stream, _) = listener.accept().unwrap();
        let request = read_http_request(&mut graph_stream);
        assert!(request.starts_with("POST /graphql "));
        assert!(request.contains(r#""version":"0.1.0""#));
        assert!(request.contains(r#""materialId":"dry:material/abs""#));
        write_json_response(&mut graph_stream, &graph_body);

        let (mut profile_stream, _) = listener.accept().unwrap();
        let request = read_http_request(&mut profile_stream);
        assert!(request.starts_with("GET /profile "));
        use std::io::Write as _;
        write!(
            profile_stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            profile.len()
        )
        .unwrap();
        profile_stream.write_all(profile).unwrap();
    });

    let out = Command::new(bin())
        .args([
            "printer",
            "resolve",
            "voron",
            "--version",
            "0.1.0",
            "--material",
            "dry:material/abs",
            "--source",
            &format!("http://{address}"),
        ])
        .output()
        .unwrap();
    server.join().unwrap();

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, b"{\"version\":1,\"name\":\"ABS 0.4\"}\n");
}

// Drives the real `dry` binary through the licence gate using the committed test signing key, which
// `crates/cli/src/main.rs` accepts only under `cfg!(debug_assertions)` — a shipping binary must never
// honour a test key. This test therefore cannot express its precondition in a release build: the
// binary exits 2 ("requires a license") before reaching the behaviour under test. Gated rather than
// deleted, because the behaviour is real; gated rather than left failing, because CI runs only debug
// and the failure was invisible there.
#[cfg(debug_assertions)]
#[cfg(feature = "moonraker")]
#[test]
fn upload_print_exits_nonzero_when_moonraker_does_not_start_the_job() {
    use std::io::ErrorKind;
    use std::net::TcpListener;
    use std::thread;
    use std::time::{Duration, Instant};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut served = 0;
        while served < 2 && Instant::now() < deadline {
            let (mut stream, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(error) => panic!("mock Moonraker accept failed: {error}"),
            };
            let request = read_http_request(&mut stream);
            match served {
                0 => {
                    assert!(request.starts_with("POST /server/files/upload "));
                    write_json_response(&mut stream, r#"{"item":{"path":"expected.gcode"}}"#);
                }
                1 => {
                    assert!(request.starts_with("POST /printer/print/start "));
                    assert!(request.contains(r#"{"filename":"expected.gcode"}"#));
                    write_json_response(&mut stream, r#"{"result":false}"#);
                }
                _ => unreachable!(),
            }
            served += 1;
        }
        assert_eq!(served, 2, "CLI did not make both Moonraker requests");
    });

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/vectors/minimal_line/expected.gcode");
    let out = Command::new(bin())
        .args([
            "upload",
            path.to_str().unwrap(),
            "--moonraker",
            &format!("http://{address}"),
            "--print",
            "--force",
            "--json",
        ])
        .env("DRY_LICENSE", team_token().trim())
        .env("DRY_LICENSE_ALLOW_TEST_KEY", "1")
        .output()
        .unwrap();
    server.join().unwrap();

    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr)
        .contains("Moonraker rejected the request: print start response reported failure"));
}

/// `upload --print` with a profile, every limit and a Moonraker that accepts everything. Returns the exit
/// code, the requested paths and what was written to stderr.
#[cfg(feature = "moonraker")]
fn upload_and_print(name: &str, gcode: &str) -> (Option<i32>, Vec<String>, String) {
    let profile = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/examples/profiles/prusa-mk4-pla.json");
    let (code, requests, stderr) = upload(name, gcode, &profile, &["--print", "--monotonic-z"]);
    let path = |request: String| request.split(' ').nth(1).unwrap().to_string();
    (code, requests.into_iter().map(path).collect(), stderr)
}

/// `upload` with `args` to a Moonraker that takes everything: the exit code, the requests and stderr with stdout.
#[cfg(debug_assertions)]
#[cfg(feature = "moonraker")]
fn upload(
    name: &str,
    gcode: &str,
    profile: &std::path::Path,
    args: &[&str],
) -> (Option<i32>, Vec<String>, String) {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let file = temp_path(name);
    std::fs::write(&file, gcode).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let server = std::thread::spawn({
        let done = done.clone();
        move || {
            let mut requests = Vec::new();
            for stream in listener.incoming() {
                if done.load(Ordering::SeqCst) {
                    break;
                }
                let mut stream = stream.unwrap();
                requests.push(read_http_request(&mut stream));
                let body = match requests.len() {
                    1 => r#"{"item":{"path":"part.gcode"}}"#,
                    _ => r#"{"result":"ok"}"#,
                };
                write_json_response(&mut stream, body);
            }
            requests
        }
    });
    let out = Command::new(bin())
        .args([
            "upload",
            file.to_str().unwrap(),
            "--moonraker",
            &format!("http://{address}"),
            "--profile",
            profile.to_str().unwrap(),
        ])
        .args(args)
        .env("DRY_LICENSE", team_token().trim())
        .env("DRY_LICENSE_ALLOW_TEST_KEY", "1")
        .output()
        .unwrap();
    // The last connection only wakes the server up.
    done.store(true, Ordering::SeqCst);
    std::net::TcpStream::connect(address).unwrap();
    let requests = server.join().unwrap();
    std::fs::remove_file(&file).unwrap();
    let said = [out.stderr, out.stdout].concat();
    let stderr = String::from_utf8_lossy(&said).into_owned();
    (out.status.code(), requests, stderr)
}

/// 3 mm of filament in a file that never states `M82` or `M83`: absolute `E`, as every firmware has it from power-on.
/// Read as relative it is 6 mm, and the last two moves flow above 6 mm³/s (F93).
const UNSTATED_E: &str = "G92 E0\nG1 X0 Y0 Z0.2 F1200\nG1 X10 E1\nG1 X20 E2\nG1 X30 E3\n";
const FLOW_6: &str = r#""material": {"max_volumetric_flow_mm3_s": 6}"#;
const E_ASSUMED: &str = "E is taken as absolute";

/// The filament that a program pushes, counted by hand as Klipper does.
fn pushed(gcode: &str) -> f64 {
    let (mut relative, mut at, mut sum) = (false, 0.0, 0.0);
    for line in gcode.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let e = words.iter().find_map(|word| word.strip_prefix('E'));
        let e = e.map(|value| value.parse::<f64>().unwrap());
        match (words.first(), e) {
            (Some(&"M82" | &"M83"), _) => relative = words[0] == "M83",
            (Some(&"G92"), Some(value)) => at = value,
            (_, Some(value)) => {
                sum += if relative { value } else { value - at };
                at = if relative { at + value } else { value };
            }
            _ => {}
        }
    }
    sum
}

/// The same for `upload`, which sends the file but does not start it: a printer that is still in `M83` pushes
/// amounts that no rule has judged.
#[cfg(debug_assertions)]
#[cfg(feature = "moonraker")]
#[test]
fn an_unstated_mode_of_e_is_uploaded_and_not_started() {
    for flavor in ["klipper", "duet", "marlin", "none"] {
        let profile = limiting_profile("unstated_e_upload", flavor, FLOW_6);
        for rewrite in [&[][..], &["--rewrite", "safe"]] {
            for (args, code, sent) in [
                (&[][..], 0, 1),
                (&["--print"], 1, 0),
                (&["--print", "--json"], 1, 0),
                (&["--print", "--force"], 0, 2),
            ] {
                let args = [rewrite, args].concat();
                let (exit, requests, said) =
                    upload("unstated_e_upload", UNSTATED_E, &profile, &args);
                let context = format!("{flavor} {args:?}\n{said}");
                assert_eq!((exit, requests.len()), (Some(code), sent), "{context}");
                assert_eq!(said.matches(E_ASSUMED).count(), 1, "{context}");
                assert_eq!(
                    said.contains("before it states M82 or M83"),
                    code == 1,
                    "{context}"
                );
                assert_eq!(
                    said.contains(r#""gate": "reject""#),
                    args.contains(&"--json")
                );
                if let Some(request) = requests.first() {
                    let body = &request[request.find("G92 E0").unwrap()..];
                    let sent = body.split("\r\n").next().unwrap();
                    assert!((pushed(sent) - 3.0).abs() < 1e-6, "{context}\n{sent}");
                }
            }
        }
        std::fs::remove_file(profile).unwrap();
    }
}

/// On a Klipper that is still in `M83` the last two moves push cold, and as absolute `E` they push nothing.
#[cfg(debug_assertions)]
#[cfg(feature = "moonraker")]
#[test]
fn a_print_that_would_push_cold_in_m83_is_not_started() {
    let gcode =
        "M104 S200\nG92 E0\nG1 X0 Y0 Z0.2 F1200\nG1 X60 E2\nM104 S20\nG1 X120 E2\nG1 X180 E2\n";
    let limit = r#""material": {"min_temp": 180}"#;
    let profile = limiting_profile("unstated_e_cold", "klipper", limit);
    let (code, requests, said) = upload("unstated_e_cold", gcode, &profile, &["--print"]);
    assert_eq!((code, requests.len()), (Some(1), 0), "{said}");
    // The limit counts once the file says so.
    let stated = format!("M83\n{gcode}");
    let (_, _, said) = upload("unstated_e_cold", &stated, &profile, &["--print"]);
    assert_eq!(said.matches("cold-extrusion").count(), 2, "{said}");
    std::fs::remove_file(profile).unwrap();
}

/// Every command that reads G-code takes an unstated mode of `E` for absolute, whatever the profile, and says so once.
#[test]
fn an_unstated_mode_of_e_is_absolute_and_said_once_in_every_command() {
    let relative = "M83\nG1 X0 Y0 Z0.2 F1200\nG1 X10 E1\nG1 X20 E1\nG1 X30 E1\n";
    let absolute = format!("M82\n{UNSTATED_E}");
    let rewritten = temp_path("unstated_e_rewritten.gcode");
    for (what, gcode) in [("none", UNSTATED_E), ("M82", &absolute), ("M83", relative)] {
        let file = temp_path(&format!("unstated_e_{what}.gcode"));
        std::fs::write(&file, gcode).unwrap();
        for flavor in ["klipper", "duet", "marlin", "none"] {
            let profile = limiting_profile("unstated_e", flavor, FLOW_6);
            let run = |args: &[&str]| {
                let out = Command::new(bin())
                    .args([args[0], file.to_str().unwrap()])
                    .args(["--profile", profile.to_str().unwrap()])
                    .args(&args[1..])
                    .output()
                    .unwrap();
                let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                let context = format!("{args:?} {flavor}, stated: {what}\n{stderr}");
                assert!(out.status.success(), "{context}");
                let said = stderr.matches(E_ASSUMED).count();
                assert_eq!(said, usize::from(what == "none"), "{context}");
                (String::from_utf8(out.stdout).unwrap(), context)
            };
            let json = |args: &[&str]| -> (serde_json::Value, String) {
                let (stdout, context) = run(args);
                (serde_json::from_str(&stdout).unwrap(), context)
            };
            let is_3 = |value: &serde_json::Value, context: &str| {
                let value = value.as_f64().unwrap();
                assert!((value - 3.0).abs() < 1e-9, "{value} mm: {context}");
            };

            let (ir, context) = json(&["import-gcode"]);
            let filament = ir["segments"].as_array().unwrap().iter();
            let sum: f64 = filament.map(|s| s["filament"].as_f64().unwrap()).sum();
            is_3(&sum.into(), &context);
            let (review, context) = json(&["review-gcode", "--json"]);
            is_3(&review["metrics"]["filament_length"], &context);
            // It is a note, not a finding.
            assert_eq!(review["findings"], serde_json::json!([]), "{context}");
            let (batch, context) = json(&["review-batch", "--json"]);
            is_3(
                &batch["results"][0]["review"]["metrics"]["filament_length"],
                &context,
            );
            let (trace, context) = json(&["trace-gcode"]);
            is_3(&trace["trace"]["filament_mm"], &context);
            let (explain, context) = json(&["explain", "--json"]);
            is_3(
                &explain["reports"]["trace"]["trace"]["filament_mm"],
                &context,
            );
            let (forensics, context) = json(&["forensics-gcode", "--json"]);
            let flow = forensics["features"][0]["peak_flow_mm3_s"]
                .as_f64()
                .unwrap();
            assert!(flow < 6.0, "{flow} mm³/s: {context}");

            for mode in [
                &[][..],
                &["--optimize"],
                &["--mode", "safe"],
                &["--mode", "balanced"],
                &["--mode", "max"],
            ] {
                for absolute_e in [&[][..], &["--absolute-e"]] {
                    let out = ["--out", rewritten.to_str().unwrap()];
                    let (_, context) = run(&[&["rewrite-gcode"], mode, absolute_e, &out].concat());
                    let text = std::fs::read_to_string(&rewritten).unwrap();
                    // `max` coasts: it leaves out the end of a bead.
                    let least = if mode.contains(&"max") {
                        2.5
                    } else {
                        3.0 - 1e-6
                    };
                    let sum = pushed(&text);
                    assert!(
                        (least..3.0 + 1e-6).contains(&sum),
                        "{sum} mm: {context}\n{text}"
                    );
                }
            }
            std::fs::remove_file(profile).unwrap();
        }
        std::fs::remove_file(file).unwrap();
    }
    std::fs::remove_file(rewritten).unwrap();
}

/// Programs whose last move breaks a limit on one kind of firmware only, because an absolute `E` comes after
/// relative ones (F80): name, program, limit, rule, and whether it is Klipper and Marlin that break it.
const TWO_AMOUNTS: [(&str, &str, &str, &str, bool); 6] = [
    (
        "flow",
        "M104 S200\nM83\nG1 X10 Y10 Z0.3 F1200\nG1 E-5\nM82\nG1 X20 E6\n",
        r#""material": {"max_volumetric_flow_mm3_s": 40}"#,
        "max-flow",
        true,
    ),
    (
        "flow_duet",
        "M104 S200\nM83\nG1 X10 Y10 Z0.3 F1200\nG1 X60 E2\nM82\nG1 X61 E2.04\n",
        r#""material": {"max_volumetric_flow_mm3_s": 15}"#,
        "max-flow",
        false,
    ),
    (
        "retraction",
        "M104 S200\nM82\nG1 X10 Y10 Z0.3 F1200\nM83\nG1 X60 E5\nM82\nG1 E0\n",
        r#""process": {"max_retraction_distance": 3}"#,
        "retraction-distance",
        true,
    ),
    (
        "retraction_duet",
        "M104 S200\nM82\nG1 X10 Y10 Z0.3 F1200\nG1 X60 E10\nM83\nG1 E-5\nM82\nG1 E2\n",
        r#""process": {"max_retraction_distance": 5}"#,
        "retraction-distance",
        false,
    ),
    (
        "cold",
        "M104 S100\nM83\nG1 X10 Y10 Z0.3 F1200\nG1 E-5\nM82\nG1 X61 E-1\n",
        r#""material": {"min_temp": 180}"#,
        "cold-extrusion",
        true,
    ),
    (
        "cold_duet",
        "M104 S200\nM83\nG1 X10 Y10 Z0.3 F1200\nG1 X60 E5\nM104 S100\nM82\nG1 X61 E3\n",
        r#""material": {"min_temp": 180}"#,
        "cold-extrusion",
        false,
    ),
];

/// A profile with `limit`, for `flavor` or for no firmware in particular.
fn limiting_profile(name: &str, flavor: &str, limit: &str) -> PathBuf {
    let path = temp_path(&format!("two_amounts_{name}_{flavor}.json"));
    let firmware = match flavor {
        "none" => String::new(),
        _ => format!(r#""firmware": {{"flavor": "{flavor}"}}, "#),
    };
    std::fs::write(&path, format!(r#"{{"version": 1, {firmware}{limit}}}"#)).unwrap();
    path
}

/// With a printer's profile a limit is judged as that firmware counts, and otherwise as each does.
#[test]
fn a_review_judges_the_filament_of_the_firmware_in_the_profile() {
    for (name, gcode, limit, rule, klipper_breaks) in TWO_AMOUNTS {
        let file = temp_path(&format!("two_amounts_{name}.gcode"));
        std::fs::write(&file, gcode).unwrap();
        for flavor in ["klipper", "marlin", "duet", "none", "rs274"] {
            let profile = limiting_profile(name, flavor, limit);
            let named = ["klipper", "marlin", "duet"].contains(&flavor);
            let breaks = named && (flavor != "duet") == klipper_breaks;
            for command in ["review-gcode", "review-batch", "explain"] {
                let out = Command::new(bin())
                    .args([command, file.to_str().unwrap()])
                    .args(["--json", "--profile", profile.to_str().unwrap()])
                    .output()
                    .unwrap();
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                let context = format!("{command} {name} {flavor}\n{text}");
                if command != "explain" {
                    assert_eq!(out.status.code(), Some(i32::from(breaks)), "{context}");
                }
                let error = text.contains(&format!(r#""rule": "{rule}""#));
                assert_eq!(error, breaks, "{context}");
                let not_checked = text.contains(&format!("{rule} was not checked"));
                assert_eq!(not_checked, !named, "{context}");
                let reason = text.contains("state the coordinate with G92 E");
                assert_eq!(reason, !named, "{context}");
            }
            std::fs::remove_file(profile).unwrap();
        }
        std::fs::remove_file(&file).unwrap();
    }
}

/// The IR of `import-gcode` and the metrics of `rewrite-gcode` have the filament of the firmware in the profile.
#[test]
fn import_and_rewrite_count_the_filament_of_the_firmware_in_the_profile() {
    let (name, gcode, limit, ..) = TWO_AMOUNTS[1];
    let file = temp_path("two_amounts_import.gcode");
    let rewritten = temp_path("two_amounts_import_rewritten.gcode");
    std::fs::write(&file, gcode).unwrap();
    // The last move pushes 0.04 mm on Klipper and Marlin and 2.04 mm on RepRapFirmware, after 2 mm.
    for (flavor, last) in [
        ("klipper", 0.04),
        ("marlin", 0.04),
        ("duet", 2.04),
        ("none", 0.04),
    ] {
        let profile = limiting_profile(name, flavor, limit);
        let run = |args: &[&str]| {
            let out = Command::new(bin())
                .args(args)
                .args(["--profile", profile.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(out.status.success(), "{flavor}: {out:?}");
            let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            (json, String::from_utf8_lossy(&out.stderr).into_owned())
        };
        let is = |value: &serde_json::Value, expected: f64| {
            let value = value.as_f64().unwrap();
            assert!((value - expected).abs() < 1e-9, "{flavor}: {value}");
        };
        let (ir, stderr) = run(&["import-gcode", file.to_str().unwrap()]);
        is(&ir["segments"][2]["filament"], last);
        assert_eq!(stderr.contains("line 6: G1"), flavor == "none", "{stderr}");
        let (report, _) = run(&[
            "rewrite-gcode",
            file.to_str().unwrap(),
            "--mode",
            "safe",
            "--json",
            "--out",
            rewritten.to_str().unwrap(),
        ]);
        for metrics in ["metrics_before", "metrics_after"] {
            is(&report[metrics]["filament_length"], 2.0 + last);
        }
        std::fs::remove_file(profile).unwrap();
    }
    std::fs::remove_file(file).unwrap();
    std::fs::remove_file(rewritten).unwrap();
}

/// `upload` sends to Klipper only, so a limit that Klipper breaks stops it and one that only RepRapFirmware
/// breaks does not, whatever the profile says. Port 9 is closed: a network error means that the gate let it pass.
#[cfg(debug_assertions)]
#[cfg(feature = "moonraker")]
#[test]
fn upload_judges_the_filament_as_klipper_counts_it() {
    for (name, gcode, limit, _, klipper_breaks) in TWO_AMOUNTS {
        let file = temp_path(&format!("two_amounts_upload_{name}.gcode"));
        std::fs::write(&file, gcode).unwrap();
        for flavor in ["klipper", "marlin", "duet", "none"] {
            let profile = limiting_profile(name, flavor, limit);
            for rewrite in [&[][..], &["--rewrite", "safe"]] {
                let out = Command::new(bin())
                    .args(["upload", file.to_str().unwrap()])
                    .args(["--moonraker", "http://127.0.0.1:9"])
                    .args(["--profile", profile.to_str().unwrap()])
                    .args(rewrite)
                    .env("DRY_LICENSE", team_token().trim())
                    .env("DRY_LICENSE_ALLOW_TEST_KEY", "1")
                    .output()
                    .unwrap();
                let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                let context = format!("{name} {flavor} {rewrite:?}\n{stderr}");
                let stopped = stderr.contains("upload blocked by 1 error finding(s)");
                assert_eq!(stopped, klipper_breaks, "{context}");
                let sent = stderr.contains("network error");
                assert_eq!(sent, !klipper_breaks, "{context}");
                assert!(!stderr.contains("was not checked on"), "{context}");
                let told = stderr.contains("checked as Klipper counts it");
                assert_eq!(told, ["marlin", "duet"].contains(&flavor), "{context}");
            }
            std::fs::remove_file(&profile).unwrap();
        }
        std::fs::remove_file(&file).unwrap();
    }
}

/// The first moves of a file state its axes one after another. That is no missing check, so a clean file
/// starts: one as a slicer writes it, and one that Dry wrote (#411).
#[cfg(feature = "moonraker")]
#[test]
fn upload_print_starts_a_clean_file() {
    let slicer = "M104 S210\nM109 S210\nG90\nM83\nG1 Z0.2 F9000\nG1 X10 Y10\nG1 X60 E1.5 F1200\n\
                  G1 E-0.8 F2100\nG1 X10 Y20 F9000\nG1 E0.8 F2100\nG1 X60 E1.5 F1200\n";
    let design: dry_core::Design = serde_json::from_str(
        r#"{"ops":[{"op":"temperature","nozzle":210},{"op":"extruder","on":false},
            {"op":"move","x":10,"y":10,"z":0.2},{"op":"extruder","on":true},{"op":"move","x":50}]}"#,
    )
    .unwrap();
    let tp = dry_core::resolve(&design, &dry_core::ResolveParams::default());
    let lines = dry_core::emit_stream(
        tp.segments.into_iter().map(Ok),
        &dry_core::EmitParams::default(),
    )
    .unwrap();
    for (name, gcode) in [
        ("upload_clean_slicer.gcode", slicer.to_string()),
        ("upload_clean_dry.gcode", lines.join("\n") + "\n"),
    ] {
        let (code, paths, stderr) = upload_and_print(name, &gcode);
        assert_eq!(code, Some(0), "{gcode}\n{stderr}");
        assert_eq!(
            paths,
            ["/server/files/upload", "/printer/print/start"],
            "{stderr}"
        );
    }
}

/// A file that prints before it states where it is cannot be checked, and does not start by itself.
#[cfg(feature = "moonraker")]
#[test]
fn upload_print_does_not_start_a_file_with_an_unchecked_rule() {
    let gcode = "M104 S210\nM83\nG1 X10 Y10 F6000\nG1 X60 E1.5 F1200\n";
    let (code, paths, stderr) = upload_and_print("upload_unchecked.gcode", gcode);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(paths.is_empty(), "{paths:?}");
    assert!(
        stderr.contains("bounds was not checked on 1 move: its Z position is unknown"),
        "{stderr}"
    );
    assert!(stderr.contains("auto-print blocked because warning findings are present"));
}

/// Marlin and Klipper do not run the `M106` of this line, so the print does not start by itself (#413).
#[cfg(feature = "moonraker")]
#[test]
fn upload_print_does_not_start_a_file_with_a_command_behind_another_one() {
    let gcode = "M104 S210\nM83\nG1 X10 Y10 Z0.2 F6000\nG90 M106 S255\nG1 X60 E1.5 F1200\n";
    let (code, paths, stderr) = upload_and_print("upload_two_commands.gcode", gcode);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(paths.is_empty(), "{paths:?}");
    assert!(stderr.contains("line 4: G90 M106 is preserved"), "{stderr}");
}

#[test]
fn emit_reproduces_the_fixture_gcode() {
    let path = fixture("gcode", "square");
    let out = Command::new(bin()).arg("emit").arg(&path).output().unwrap();
    assert!(out.status.success());
    let got: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();

    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let want: Vec<String> = doc["expected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(got, want, "`dry emit` output must match the fixture g-code");
}

#[test]
fn emit_five_axis_respects_profile_model_and_flag_override() {
    let path = fixture("gcode", "square");
    let profile = temp_path("five_axis_profile.json");
    std::fs::write(
        &profile,
        r#"{
          "version": 1,
          "machine": {
            "five_axis": {
              "type": "bc",
              "pivot_offset": [0.0, 0.0, 0.0],
              "rotary_offset": [0.0, 0.0]
            }
          }
        }"#,
    )
    .unwrap();
    let emit = |flags: &[&str]| {
        Command::new(bin())
            .args(["emit", path.to_str().unwrap(), "--five-axis"])
            .args(flags)
            .output()
            .unwrap()
    };
    let profile_flags = ["--profile", profile.to_str().unwrap()];

    // The models of the profile and of the flag are told apart by which one is refused (#386).
    for (flags, model) in [
        (&profile_flags[..], "5-axis B/C output is disabled"),
        (
            &[&profile_flags[..], &["--rotary-axes", "ac"]].concat(),
            "5-axis A/C output is disabled",
        ),
        (
            &[&profile_flags[..], &["--rotary-axes", "ab"]].concat(),
            "5-axis A/B output is disabled",
        ),
    ] {
        let out = emit(flags);
        assert!(!out.status.success(), "{flags:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(model), "{flags:?}: {stderr}");
    }

    let _ = std::fs::remove_file(profile);
}

#[test]
fn emit_five_axis_defaults_to_reference_bc_when_no_kinematics_provided() {
    let path = std::env::temp_dir().join(format!(
        "dry-cli-five-axis-default-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"{
          "version": 0,
          "segments": [
            {
              "start": [0.0, 0.0, 0.2],
              "end": [10.0, 0.0, 0.2],
              "travel": false,
              "speed": 1000.0,
              "length": 10.0,
              "volume": 0.5,
              "filament": 0.2,
              "kind": "line",
              "centre": null,
              "clockwise": false,
              "orientation": [1.0, 0.0, 0.0]
            }
          ]
        }"#,
    )
    .unwrap();

    let emit = |flags: &[&str]| {
        Command::new(bin())
            .args(["emit", path.to_str().unwrap(), "--five-axis"])
            .args(flags)
            .output()
            .unwrap()
    };
    let implicit = emit(&[]);
    assert!(!implicit.status.success() && implicit.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&implicit.stderr).contains("5-axis B/C output is disabled"),
        "absent machine.five_axis and --rotary-axes should use the reference BC model"
    );
    assert_eq!(implicit.stderr, emit(&["--rotary-axes", "bc"]).stderr);

    let _ = std::fs::remove_file(path);
}

#[test]
fn emit_profile_linuxcnc_flavor_is_implicit_rs274_with_step_nc() {
    let path = fixture("vectors/five_axis", "input");
    let profile_path = std::env::temp_dir().join(format!(
        "dry-cli-emit-profile-linuxcnc-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &profile_path,
        r#"{
          "version": 1,
          "firmware": {
            "flavor": "linuxcnc"
          },
          "machine": {
            "five_axis": "ab"
          }
        }"#,
    )
    .unwrap();
    let step_nc = std::env::temp_dir().join(format!(
        "dry-cli-linuxcnc-step-nc-{}-{}.xml",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    let out = Command::new(bin())
        .args([
            "emit",
            path.to_str().unwrap(),
            "--profile",
            profile_path.to_str().unwrap(),
            "--step-nc",
            step_nc.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "linuxcnc flavor should imply RS-274 emit (without --format)"
    );

    let gcode = String::from_utf8(out.stdout).unwrap();
    let parsed = parse_gcode_lines(&gcode).unwrap();
    let motion_count = parsed
        .iter()
        .filter(|line| matches!(line.record, GcodeRecord::Motion(_)))
        .count();
    assert_eq!(motion_count, 1);
    assert!(
        gcode.contains("G1") && !gcode.contains("LIN ") && !gcode.contains("WAIT"),
        "profile-driven RS-274 should not emit robot style words"
    );

    let imported = import_gcode(
        &gcode,
        &GcodeImportParams {
            relative_e: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(imported.segments.len(), 1);

    let sidecar = std::fs::read_to_string(&step_nc).unwrap();
    assert!(sidecar.contains("<stepnc"));
    assert!(sidecar.contains("workingstep id=\"ws-0\""));

    let _ = std::fs::remove_file(profile_path);
    let _ = std::fs::remove_file(step_nc);
}

#[test]
fn emit_profile_robot_krl_flavor_emits_a_kuka_module() {
    let path = fixture("vectors/five_axis", "input");
    let profile_path = std::env::temp_dir().join(format!(
        "dry-cli-emit-profile-robot-krl-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &profile_path,
        r#"{
          "version": 1,
          "firmware": {
            "flavor": "robot-krl"
          },
          "machine": {
            "five_axis": "bc"
          }
        }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "emit",
            path.to_str().unwrap(),
            "--profile",
            profile_path.to_str().unwrap(),
            "--five-axis",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "robot-krl profile should imply robot-motion emit (without --format)"
    );

    let program = String::from_utf8(out.stdout).unwrap();
    assert!(program.starts_with("DEF dry ( )\n"), "{program}");
    assert!(program.trim_end().ends_with("\nEND"), "{program}");
    assert_eq!(krl_motion_lines(&program).len(), 1, "{program}");
    assert!(
        !program.contains("G4 P") && !program.contains("G1 ") && !program.contains("G0 "),
        "robot profile should not emit RS-274 / GRBL words"
    );

    let _ = std::fs::remove_file(profile_path);
}

#[test]
fn emit_rotary_axes_flag_and_legacy_kinematics_alias_are_equivalent() {
    // The rotary-axes selector was renamed `--kinematics` → `--rotary-axes`; the old name stays a
    // visible alias. Both must be accepted and produce byte-identical g-code for the same value.
    let path = fixture("gcode", "square");
    let run = |flag: &str| {
        let out = Command::new(bin())
            .args(["emit", path.to_str().unwrap(), flag, "ac"])
            .output()
            .unwrap();
        assert!(out.status.success(), "`dry emit {flag} ac` must succeed");
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        run("--rotary-axes"),
        run("--kinematics"),
        "`--kinematics` must remain a working alias of `--rotary-axes`"
    );
}

#[test]
fn emit_grbl_flag_uses_grbl_output_mode() {
    let path = std::env::temp_dir().join(format!(
        "dry-cli-grbl-emit-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    std::fs::write(
        &path,
        r#"{"version":0,"segments":[{"start":[null,null,null],"end":[null,null,null],"travel":false,"speed":1000.0,"length":0.0,"volume":0.0,"filament":0.0,"kind":"dwell","dwell_s":1.5}]}"#,
    )
    .unwrap();

    let rs274 = Command::new(bin())
        .args(["emit", path.to_str().unwrap(), "--format", "rs274"])
        .output()
        .unwrap();
    assert!(
        rs274.status.success(),
        "dry emit --format rs274 should succeed"
    );

    let grbl = Command::new(bin())
        .args(["emit", path.to_str().unwrap(), "--format", "grbl"])
        .output()
        .unwrap();
    assert!(
        grbl.status.success(),
        "dry emit --format grbl should succeed"
    );

    let rs274_stdout = String::from_utf8(rs274.stdout).unwrap();
    let grbl_stdout = String::from_utf8(grbl.stdout).unwrap();
    assert_eq!(
        rs274_stdout.trim(),
        "G4 S1.5",
        "rs274 output should use S dwell syntax"
    );
    assert_eq!(
        grbl_stdout.trim(),
        "G4 P1.5",
        "grbl output should use P dwell syntax"
    );

    let _ = std::fs::remove_file(path);
}

#[test]
fn emit_krl_flag_uses_krl_output_mode() {
    let path = std::env::temp_dir().join(format!(
        "dry-cli-krl-emit-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    std::fs::write(
        &path,
        r#"{"version":0,"segments":[{"start":[null,null,null],"end":[10.0,null,null],"travel":true,"speed":1500.0,"length":10.0,"volume":0.0,"filament":0.0,"kind":"line","centre":null,"clockwise":false}]}"#,
    )
    .unwrap();

    let krl = Command::new(bin())
        .args(["emit", path.to_str().unwrap(), "--format", "krl"])
        .output()
        .unwrap();
    assert!(krl.status.success(), "dry emit --format krl should succeed");

    // A whole module, not a bare motion line. The travel becomes a PTP, which carries no
    // `$VEL.CP` because that variable does not govern a joint move (crates/core/src/emit/krl.rs).
    assert_eq!(
        String::from_utf8(krl.stdout).unwrap(),
        concat!(
            "DEF dry ( )\n",
            ";  Emitted by dry: never run on a KUKA controller or simulator.\n",
            ";  The structure of THIS program has not been checked either -- dry emits KRL,\n",
            ";  it does not parse it. tools/krl_check.sh checks a file against an external\n",
            ";  KRL grammar that nobody here wrote.\n",
            ";  PTP speed is $VEL_AXIS[] (percent of maximum), which dry does not set.\n",
            "  $TOOL = {X 0.0, Y 0.0, Z 0.0, A 0.0, B 0.0, C 0.0}\n",
            "  $BASE = {X 0.0, Y 0.0, Z 0.0, A 0.0, B 0.0, C 0.0}\n",
            "  PTP {E6POS: X 10.0}\n",
            "END\n",
        ),
        "krl output should be a DEF/END module"
    );

    let _ = std::fs::remove_file(path);
}

#[test]
fn emit_krl_output_is_one_kuka_instruction_per_segment() {
    let path = std::env::temp_dir().join(format!(
        "dry-cli-krl-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"{
          "version": 0,
          "segments": [
            {
              "start": [null, null, null],
              "end": [20.0, 0.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [20.0, 0.0, 0.0],
              "end": [20.0, 20.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [20.0, 20.0, 0.0],
              "end": [0.0, 20.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [0.0, 20.0, 0.0],
              "end": [0.0, 0.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [0.0, 0.0, 0.0],
              "end": [0.0, 0.0, 0.0],
              "travel": true,
              "speed": 1200.0,
              "length": 0.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "dwell",
              "centre": null,
              "clockwise": false,
              "dwell_s": 0.5
            }
          ]
        }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["emit", path.to_str().unwrap(), "--format", "krl"])
        .output()
        .unwrap();
    assert!(out.status.success(), "emit --format krl should succeed");

    let program = String::from_utf8(out.stdout).unwrap();
    // Four moves and a dwell. The dwell is a `WAIT SEC`, not a motion instruction, so it is
    // counted separately rather than folded into the motion count the way g-code lets it be.
    assert_eq!(krl_motion_lines(&program).len(), 4, "{program}");
    assert!(program.contains("  WAIT SEC 0.5\n"), "{program}");

    let _ = std::fs::remove_file(path);
}

#[test]
fn emit_krl_five_axis_writes_zyx_euler_angles_into_every_pose() {
    let path = std::env::temp_dir().join(format!(
        "dry-cli-krl-five-axis-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    std::fs::write(
        &path,
        r#"{
          "version": 0,
          "segments": [
            {
              "start": [null, null, null],
              "end": [10.0, 0.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 10.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false,
              "orientation": [1.0, 0.0, 0.0]
            },
            {
              "start": [10.0, 0.0, 0.0],
              "end": [10.0, 10.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 10.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false,
              "orientation": [0.0, 1.0, 0.0]
            }
          ]
        }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "emit",
            path.to_str().unwrap(),
            "--format",
            "krl",
            "--five-axis",
            "--rotary-axes",
            "bc",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "dry emit --format krl --five-axis should succeed"
    );

    let program = String::from_utf8(out.stdout).unwrap();
    // Tool axis along +X, then along +Y. KUKA A is the rotation about Z and B the tilt from +Z,
    // so the poses are (A 0, B 90) then (A 90, B 90); C is the pinned 180 deg roll. Under
    // `--five-axis` every axis the segment names is restated, exactly as the g-code renderer
    // restates them (crates/core/src/emit/gcode.rs), so the second pose repeats X and Z.
    assert_eq!(
        krl_motion_lines(&program),
        [
            "  LIN {E6POS: X 10.0, Y 0.0, Z 0.0, A 0.0, B 90.0, C 180.0}",
            "  LIN {E6POS: X 10.0, Y 10.0, Z 0.0, A 90.0}",
        ],
        "{program}"
    );

    let _ = std::fs::remove_file(path);
}

#[test]
fn emit_rs274_flag_uses_rs274_output_mode() {
    let path = fixture("gcode", "square");
    let default = Command::new(bin()).arg("emit").arg(&path).output().unwrap();
    assert!(default.status.success());

    let rs274 = Command::new(bin())
        .args(["emit", path.to_str().unwrap(), "--format", "rs274"])
        .output()
        .unwrap();
    assert!(
        rs274.status.success(),
        "dry emit --format rs274 should succeed"
    );

    let rs274_out = String::from_utf8(rs274.stdout).unwrap();
    let default_out = String::from_utf8(default.stdout).unwrap();

    // RS-274 controllers have no E axis: the motion is the same, the extruder words are gone.
    assert!(
        default_out.contains('E'),
        "the FFF fixture should carry extruder words to make this test meaningful"
    );
    assert!(
        !rs274_out.contains('E'),
        "rs274 output must carry no extruder word: {rs274_out}"
    );
    let strip_e = |s: &str| {
        s.lines()
            .map(|l| {
                l.split_whitespace()
                    .filter(|t| !t.starts_with('E'))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        rs274_out.trim_end(),
        strip_e(&default_out).trim_end(),
        "rs274 motion should otherwise match the default target"
    );
}

#[test]
fn emit_rs274_output_is_parseable_and_step_nc_is_written() {
    let path = std::env::temp_dir().join(format!(
        "dry-cli-rs274-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let step_nc = std::env::temp_dir().join(format!(
        "dry-cli-rs274-step-nc-{}-{}.xml",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"{
          "version": 0,
          "segments": [
            {
              "start": [null, null, null],
              "end": [20.0, 0.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [20.0, 0.0, 0.0],
              "end": [20.0, 20.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [20.0, 20.0, 0.0],
              "end": [0.0, 20.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [0.0, 20.0, 0.0],
              "end": [0.0, 0.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [0.0, 0.0, 0.0],
              "end": [0.0, 0.0, 0.0],
              "travel": true,
              "speed": 1200.0,
              "length": 0.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "dwell",
              "centre": null,
              "clockwise": false,
              "dwell_s": 0.5
            }
          ]
        }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "emit",
            path.to_str().unwrap(),
            "--format",
            "rs274",
            "--step-nc",
            step_nc.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "emit --format rs274 --step-nc should succeed"
    );

    let gcode = String::from_utf8(out.stdout).unwrap();
    let parsed = parse_gcode_lines(&gcode).unwrap();
    let motion_count = parsed
        .iter()
        .filter(|line| matches!(line.record, GcodeRecord::Motion(_)))
        .count();
    assert_eq!(
        motion_count, 5,
        "RS-274 emit should produce one motion record per segment"
    );
    let imported = import_gcode(
        &gcode,
        &GcodeImportParams {
            relative_e: false,
            ..GcodeImportParams::default()
        },
    )
    .unwrap();
    assert_eq!(imported.segments.len(), 5);
    assert_eq!(imported.segments.last().unwrap().kind, SegmentKind::Dwell);

    let sidecar = std::fs::read_to_string(&step_nc).unwrap();
    assert!(sidecar.contains("<stepnc"));
    assert!(sidecar.contains("workingstep id=\"ws-4\""));

    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(step_nc);
}

#[test]
fn emit_rs274_with_step_nc_is_parseable_and_tracks_toolframe() {
    let out_path = fixture("vectors/five_axis", "input");
    let step_nc = std::env::temp_dir().join(format!(
        "dry-cli-rs274-five-axis-step-nc-{}-{}.xml",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));

    let out = Command::new(bin())
        .args([
            "emit",
            out_path.to_str().unwrap(),
            "--format",
            "rs274",
            "--step-nc",
            step_nc.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "emit --format rs274 should succeed for the oriented fixture"
    );

    let gcode = String::from_utf8(out.stdout).unwrap();
    let parsed = parse_gcode_lines(&gcode).unwrap();
    let motion_count = parsed
        .iter()
        .filter(|line| matches!(line.record, GcodeRecord::Motion(_)))
        .count();
    assert_eq!(
        motion_count, 1,
        "rs274 output should contain one motion line for the fixture"
    );

    let imported = import_gcode(
        &gcode,
        &GcodeImportParams {
            relative_e: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(imported.segments.len(), 1);

    let sidecar = std::fs::read_to_string(&step_nc).unwrap();
    assert!(sidecar.contains("<toolframe"));
    assert!(sidecar.contains("workingstep id=\"ws-0\""));

    let _ = std::fs::remove_file(step_nc);
}

#[test]
fn emit_grbl_output_is_parseable() {
    let path = std::env::temp_dir().join(format!(
        "dry-cli-grbl-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &path,
        r#"{
          "version": 0,
          "segments": [
            {
              "start": [null, null, null],
              "end": [20.0, 0.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [20.0, 0.0, 0.0],
              "end": [20.0, 20.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [20.0, 20.0, 0.0],
              "end": [0.0, 20.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "volume": 0.0,
              "length": 20.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [0.0, 20.0, 0.0],
              "end": [0.0, 0.0, 0.0],
              "travel": false,
              "speed": 1200.0,
              "length": 20.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "line",
              "centre": null,
              "clockwise": false
            },
            {
              "start": [0.0, 0.0, 0.0],
              "end": [0.0, 0.0, 0.0],
              "travel": true,
              "speed": 1200.0,
              "length": 0.0,
              "volume": 0.0,
              "filament": 0.0,
              "kind": "dwell",
              "centre": null,
              "clockwise": false,
              "dwell_s": 0.5
            }
          ]
        }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["emit", path.to_str().unwrap(), "--format", "grbl"])
        .output()
        .unwrap();
    assert!(out.status.success(), "emit --format grbl should succeed");

    let gcode = String::from_utf8(out.stdout).unwrap();
    let parsed = parse_gcode_lines(&gcode).unwrap();
    let motion_count = parsed
        .iter()
        .filter(|line| matches!(line.record, GcodeRecord::Motion(_)))
        .count();
    assert_eq!(
        motion_count, 5,
        "GRBL emit should produce one motion record per segment"
    );
    let imported = import_gcode(
        &gcode,
        &GcodeImportParams {
            relative_e: false,
            ..GcodeImportParams::default()
        },
    )
    .unwrap();
    assert_eq!(imported.segments.len(), 5);
    assert_eq!(imported.segments.last().unwrap().kind, SegmentKind::Dwell);

    let _ = std::fs::remove_file(path);
}

#[test]
fn emit_with_step_nc_sidecar_writes_intent_file() {
    let path = fixture("gcode", "square");
    let tmp = std::env::temp_dir().join(format!(
        "dry-step-nc-{}-{}.xml",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    let out = Command::new(bin())
        .args(["emit", path.to_str().unwrap(), "--step-nc"])
        .arg(&tmp)
        .output()
        .unwrap();
    assert!(out.status.success(), "emit --step-nc should succeed");

    let step_nc = std::fs::read_to_string(&tmp).unwrap();
    assert!(step_nc.starts_with("<?xml version=\"1.0\""));
    assert!(step_nc.contains("<stepnc"));

    std::fs::remove_file(tmp).unwrap();
}

#[test]
fn simulate_json_is_valid_and_matches_the_metrics() {
    let path = fixture("simulate", "square");
    let out = Command::new(bin())
        .args(["simulate", path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let metrics: Value = serde_json::from_slice(&out.stdout).expect("valid JSON metrics");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(metrics["segment_count"], doc["expected"]["segment_count"]);
    assert!(
        (metrics["total_time_s"].as_f64().unwrap()
            - doc["expected"]["total_time_s"].as_f64().unwrap())
        .abs()
            < 1e-9
    );
}

#[test]
fn pack_writes_chunked_binary_that_simulate_streams() {
    let path = fixture("simulate", "square");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let packed =
        std::env::temp_dir().join(format!("dry-cli-pack-{}-{stamp}.dry", std::process::id()));

    let out = Command::new(bin())
        .args([
            "pack",
            path.to_str().unwrap(),
            "-o",
            packed.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "pack failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let bytes = std::fs::read(&packed).unwrap();
    assert_eq!(&bytes[..4], b"DRY1");

    let out = Command::new(bin())
        .args(["simulate", packed.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&packed);
    assert!(
        out.status.success(),
        "simulate failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let metrics: Value = serde_json::from_slice(&out.stdout).expect("valid JSON metrics");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(metrics["segment_count"], doc["expected"]["segment_count"]);
    assert!(
        (metrics["total_time_s"].as_f64().unwrap()
            - doc["expected"]["total_time_s"].as_f64().unwrap())
        .abs()
            < 1e-9
    );
}

#[test]
fn pack_unpack_round_trip_is_semantically_and_byte_identical() {
    let input = fixture("simulate", "square");
    let source: Value = serde_json::from_str(&std::fs::read_to_string(&input).unwrap()).unwrap();
    let expected = Toolpath::from_json(&serde_json::to_string(&source["ir"]).unwrap()).unwrap();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = format!("dry-cli-unpack-{}-{stamp}", std::process::id());
    let packed = std::env::temp_dir().join(format!("{base}.dry"));
    let unpacked = std::env::temp_dir().join(format!("{base}.json"));
    let repacked = std::env::temp_dir().join(format!("{base}-repacked.dry"));

    for args in [
        vec![
            "pack",
            input.to_str().unwrap(),
            "-o",
            packed.to_str().unwrap(),
        ],
        vec![
            "unpack",
            packed.to_str().unwrap(),
            "-o",
            unpacked.to_str().unwrap(),
        ],
        vec![
            "pack",
            unpacked.to_str().unwrap(),
            "-o",
            repacked.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(bin()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "command failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let actual = Toolpath::from_json(&std::fs::read_to_string(&unpacked).unwrap()).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(
        std::fs::read(&repacked).unwrap(),
        std::fs::read(&packed).unwrap()
    );

    for path in [packed, unpacked, repacked] {
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn explain_json_reports_offline_evidence() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/reports/compare/slow.gcode");
    let out = Command::new(bin())
        .args(["explain", path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "explain failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bundle: Value = serde_json::from_slice(&out.stdout).expect("valid explanation bundle");
    assert_eq!(bundle["reports"]["trace"]["trace"]["segment_count"], 3);
    assert!(bundle["reports"]["forensics"].is_object());
    assert!(bundle["reports"]["verify"].is_object());
    assert!(!bundle["prompt"].as_str().unwrap_or_default().is_empty());
}

#[test]
fn schema_intent_v1_is_valid_and_requires_a_dialect() {
    let out = Command::new(bin())
        .args(["schema", "intent/1"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "schema failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let schema: Value = serde_json::from_slice(&out.stdout).expect("valid schema JSON");
    assert_eq!(schema["title"], "DryIntentV1");
    assert!(schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .any(|field| field == "dialect"));
}

#[test]
fn fleet_help_is_available_and_minimal_build_refuses_before_network() {
    let help = Command::new(bin())
        .args(["fleet", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("status"));
    assert!(stdout.contains("tune"));

    #[cfg(not(feature = "moonraker"))]
    {
        let out = Command::new(bin())
            .args(["fleet", "status", "--url", "http://127.0.0.1:9"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("compiled without moonraker support"));
    }
}

#[test]
fn import_gcode_writes_dry_ir_json() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-import-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(&input, "M83\nG1 X0 Y0 Z0.2 F9000\nG1 X10 E1.5 F1200\n").unwrap();

    let out = Command::new(bin())
        .args([
            "import-gcode",
            input.to_str().unwrap(),
            "--line-width",
            "0.45",
            "--layer-height",
            "0.2",
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "import-gcode failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let ir: Value = serde_json::from_slice(&out.stdout).expect("valid Dry IR JSON");
    assert_eq!(ir["meta"]["generator"], "dry gcode importer");
    assert_eq!(ir["segments"].as_array().unwrap().len(), 2);
    assert_eq!(ir["segments"][0]["travel"], true);
    assert_eq!(ir["segments"][1]["travel"], false);
    assert_eq!(ir["segments"][1]["end"][0], 10.0);
    assert_eq!(ir["segments"][1]["filament"], 1.5);
    assert_eq!(ir["segments"][1]["width"], 0.45);
    assert_eq!(ir["segments"][1]["height"], 0.2);
}

#[test]
fn review_gcode_reports_findings_with_source_lines() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-review-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(
        &input,
        "; header\nM83\nG1 X0 Y0 Z0.2 F9000\nM104 S210\nG1 X10 E1.5 F1200\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "review-gcode",
            input.to_str().unwrap(),
            "--bounds",
            "0,5,0,5,0,1",
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(!out.status.success(), "review-gcode should fail bounds");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("bounds"), "{text}");
    assert!(text.contains("line 5"), "{text}");
    assert!(text.contains("seg 1"), "{text}");
}

#[test]
fn review_gcode_reports_unmodeled_commands_in_json() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-unmodeled-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(&input, "G1 X1\nG28 X Y\nM84\n").unwrap();

    let out = Command::new(bin())
        .args(["review-gcode", input.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "warnings alone remain a successful review"
    );
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid ReviewReport JSON");
    let findings = report["findings"].as_array().unwrap();
    assert!(findings.iter().any(|finding| {
        finding["rule"] == "unmodeled-gcode"
            && finding["source_line"] == 2
            && finding["message"].as_str().unwrap().contains("G28")
    }));
    assert!(findings.iter().any(|finding| {
        finding["rule"] == "unmodeled-gcode"
            && finding["source_line"] == 3
            && finding["message"].as_str().unwrap().contains("M84")
    }));
}

/// A heater command that only some firmware runs fails `--min-temp`, and its line is named by every
/// command that imports (#413).
#[test]
fn a_command_behind_another_one_is_named_and_cannot_hide_cold_extrusion() {
    let input = std::env::temp_dir().join(format!("dry-cli-two-{}.gcode", std::process::id()));
    std::fs::write(
        &input,
        "M83\nM104 S200\nG1 X10 Y10 Z0.2 F6000\nG90 M104 S20\nG1 X20 E1\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(bin()).args(args).arg(&input).output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (out.status.success(), text(out.stdout), text(out.stderr))
    };
    let named = "G90 M104 is preserved but not semantically verified: G90 M104 S20";
    let (ok, text, _) = run(&["review-gcode", "--min-temp", "180"]);
    assert!(
        !ok && text.contains("cold-extrusion") && text.contains(named),
        "{text}"
    );
    let (ok, json, _) = run(&["review-gcode", "--min-temp", "180", "--json"]);
    let report: Value = serde_json::from_str(&json).unwrap();
    let findings = report["findings"].as_array().unwrap();
    assert!(
        !ok && findings
            .iter()
            .any(|f| f["message"] == named && f["source_line"] == 4)
    );
    let (ok, _, stderr) = run(&["import-gcode"]);
    assert!(
        ok && stderr.contains("line 4: G90 M104 in \"G90 M104 S20\""),
        "{stderr}"
    );
    let (ok, rewritten, _) = run(&["rewrite-gcode", "--mode", "safe"]);
    let _ = std::fs::remove_file(&input);
    assert!(ok && rewritten.contains("\nG90 M104 S20\n"), "{rewritten}");
}

/// A check that could not be made names its line and leaves the exit code alone; what is known is still
/// judged (#411). The same through `verify` on the imported IR.
#[test]
fn a_check_that_was_not_made_is_reported_and_does_not_fail_the_file() {
    let stem = format!("dry-cli-not-checked-{}", std::process::id());
    let input = std::env::temp_dir().join(format!("{stem}.gcode"));
    let ir = std::env::temp_dir().join(format!("{stem}.json"));
    for (last, ok) in [("X10", true), ("X500", false)] {
        std::fs::write(&input, format!("G28\nM83\nG1 {last} E1 F600\n")).unwrap();
        let imported = Command::new(bin())
            .args(["import-gcode", input.to_str().unwrap(), "-o"])
            .arg(&ir)
            .output()
            .unwrap();
        assert!(imported.status.success());
        for (command, file) in [("review-gcode", &input), ("verify", &ir)] {
            let out = Command::new(bin())
                .args([command, file.to_str().unwrap(), "--json"])
                .args(["--bounds", "0,200,0,200,0,200"])
                .output()
                .unwrap();
            assert_eq!(out.status.success(), ok, "{command} {last}");
            let report: Value = serde_json::from_slice(&out.stdout).expect("report JSON");
            let findings = report["findings"].as_array().unwrap();
            let of = |rule: &str| -> Vec<&Value> {
                findings.iter().filter(|f| f["rule"] == rule).collect()
            };
            assert_eq!(of("bounds").is_empty(), ok, "{command} {last}");
            let mut missing = of("not-checked");
            missing.retain(|f| f["message"].as_str().unwrap().starts_with("bounds "));
            assert_eq!(missing.len(), 2, "{command} {last}: {findings:?}");
            for (finding, axis) in missing.iter().zip(["Y", "Z"]) {
                assert_eq!(finding["severity"], "warning");
                assert_eq!(finding["segment"], 0);
                assert_eq!(
                    finding["message"],
                    format!("bounds was not checked on 1 move: its {axis} position is unknown")
                );
                if command == "review-gcode" {
                    assert_eq!(finding["source_line"], 3);
                }
            }
        }
    }
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&ir);
}

/// Stock OrcaSlicer output for a Bambu X1C or a Prusa MK4 used to abort `review-gcode` and
/// `trace-gcode` on the vendor macros in the machine start g-code — a hard exit before any report,
/// on 4/4 measured files. Both constructs are here, with the moves they used to hide.
#[test]
fn review_and_trace_gcode_survive_vendor_macros_in_slicer_start_gcode() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-slicer-dialect-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(
        &input,
        "M1002 set_gcode_claim_speed_level : 5\n\
         M221 S; push soft endstop status\n\
         M1006 A0 B10 L100 C37 D10 M60 E37 F10 N60\n\
         M862.3 P \"MK4\" ; printer model check\n\
         M862.6 P\"Input shaper\" ; FW feature check\n\
         M115 U5.0.0-RC+11963\n\
         M83\n\
         G1 X0 Y0 F600\n\
         G1 X100 E1 F600\n",
    )
    .unwrap();

    let review = Command::new(bin())
        .args(["review-gcode", input.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let trace = Command::new(bin())
        .args([
            "trace-gcode",
            input.to_str().unwrap(),
            "--window-s",
            "5",
            "--line-width",
            "0.45",
            "--layer-height",
            "0.2",
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);

    assert!(
        review.status.success(),
        "review-gcode failed on slicer start g-code: {}",
        String::from_utf8_lossy(&review.stderr)
    );
    assert!(
        trace.status.success(),
        "trace-gcode failed on slicer start g-code: {}",
        String::from_utf8_lossy(&trace.stderr)
    );

    let report: Value = serde_json::from_slice(&review.stdout).expect("valid ReviewReport JSON");
    // The two real moves are recovered, and `M1006 ... L100 ... E37 ...` is not one of them.
    assert_eq!(report["segments"], 2);
    let unmodeled: Vec<(u64, String)> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == "unmodeled-gcode")
        .map(|finding| {
            (
                finding["source_line"].as_u64().unwrap(),
                finding["message"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let expected = [
        (1, "M1002"),
        (2, "M221"),
        (3, "M1006"),
        (4, "M862.3"),
        (5, "M862.6"),
        (6, "M115"),
    ];
    assert_eq!(unmodeled.len(), expected.len(), "{unmodeled:?}");
    for ((line, message), (want_line, want_command)) in unmodeled.iter().zip(expected) {
        assert_eq!(*line, want_line);
        assert!(
            message.starts_with(&format!("{want_command} is preserved")),
            "line {line} should be reported as {want_command}: {message}"
        );
    }

    let trace: Value = serde_json::from_slice(&trace.stdout).expect("valid trace JSON");
    assert_eq!(trace["trace"]["segment_count"], 2);
}

// Drives the real `dry` binary through the licence gate using the committed test signing key, which
// `crates/cli/src/main.rs` accepts only under `cfg!(debug_assertions)` — a shipping binary must never
// honour a test key. This test therefore cannot express its precondition in a release build: the
// binary exits 2 ("requires a license") before reaching the behaviour under test. Gated rather than
// deleted, because the behaviour is real; gated rather than left failing, because CI runs only debug
// and the failure was invisible there.
#[cfg(debug_assertions)]
#[test]
#[cfg(feature = "moonraker")]
fn upload_print_without_profile_is_blocked_before_network_io() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-upload-gate-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(&input, "G1 X1\n").unwrap();

    let out = Command::new(bin())
        .args([
            "upload",
            input.to_str().unwrap(),
            "--moonraker",
            "http://127.0.0.1:9",
            "--print",
        ])
        .env("DRY_LICENSE", team_token().trim())
        .env("DRY_LICENSE_ALLOW_TEST_KEY", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("auto-print requires --profile"), "{stderr}");
    assert!(
        !stderr.contains("network error reaching Moonraker"),
        "gate must reject before network I/O: {stderr}"
    );
}

#[test]
fn review_gcode_uses_profile_contracts_and_import_defaults() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-profile-review-{}-{stamp}.gcode",
        std::process::id()
    ));
    let profile = std::env::temp_dir().join(format!(
        "dry-cli-profile-review-{}-{stamp}.json",
        std::process::id()
    ));
    std::fs::write(&input, "M83\nG1 X0 Y0 Z0.2 F9000\nG1 X10 E0.1 F1200\n").unwrap();
    std::fs::write(
        &profile,
        r#"{
          "version": 1,
          "name": "bench-profile",
          "firmware": {"flavor": "klipper"},
          "machine": {
            "build_volume": [[0, 5], [0, 5], [0, 1]],
            "feedrate_range": [1, 5000]
          },
          "material": {
            "filament_diameter": 1.75,
            "max_volumetric_flow_mm3_s": 100
          },
          "process": {
            "line_width": 0.48,
            "layer_height": 0.2
          }
        }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "review-gcode",
            input.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&profile);
    assert!(!out.status.success(), "profile bounds should fail");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("profile:   bench-profile"), "{text}");
    assert!(text.contains("bounds"), "{text}");
    assert!(text.contains("line 3"), "{text}");
}

#[test]
fn review_gcode_cli_limits_override_profile_limits() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-profile-override-{}-{stamp}.gcode",
        std::process::id()
    ));
    let profile = std::env::temp_dir().join(format!(
        "dry-cli-profile-override-{}-{stamp}.json",
        std::process::id()
    ));
    std::fs::write(&input, "M83\nG1 X0 Y0 Z0.2 F9000\nG1 X10 E0.1 F1200\n").unwrap();
    std::fs::write(
        &profile,
        r#"{
          "version": 1,
          "name": "flow-test",
          "material": {
            "filament_diameter": 1.75,
            "max_volumetric_flow_mm3_s": 0.001
          },
          "process": {
            "line_width": 0.45,
            "layer_height": 0.2
          }
        }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "review-gcode",
            input.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--max-flow",
            "999",
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&profile);
    assert!(
        out.status.success(),
        "explicit max-flow should override profile: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn trace_gcode_outputs_windowed_source_mapped_json() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-trace-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(&input, "M83\nG1 X0 Y0 F600\nG1 X100 E1 F600\n").unwrap();

    let out = Command::new(bin())
        .args([
            "trace-gcode",
            input.to_str().unwrap(),
            "--line-width",
            "0.45",
            "--layer-height",
            "0.2",
            "--window-s",
            "5",
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "trace-gcode failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json: Value = serde_json::from_slice(&out.stdout).expect("valid trace JSON");
    let windows = json["trace"]["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0]["source_line_start"], 2);
    assert_eq!(windows[0]["source_line_end"], 3);
    assert_eq!(windows[1]["source_line_start"], 3);
    assert!((json["trace"]["total_time_s"].as_f64().unwrap() - 10.0).abs() < 1e-9);
}

fn sliced_sample() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/sliced-sample.gcode")
}

#[test]
fn trace_gcode_default_format_is_unchanged() {
    // The default invocation stays byte-identical to today's: no `layers`/`analytics` keys.
    let out = Command::new(bin())
        .args(["trace-gcode", sliced_sample().to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["trace"]["layers"].as_array().unwrap().len(), 0);
    assert!(json["trace"].get("analytics").is_none());
}

#[test]
fn trace_gcode_analytics_flag_adds_layers_and_analytics() {
    let out = Command::new(bin())
        .args([
            "trace-gcode",
            sliced_sample().to_str().unwrap(),
            "--window-s",
            "1",
            "--analytics",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let layers = json["trace"]["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 2, "sliced-sample.gcode has two layers");
    assert!(json["trace"]["analytics"].is_object());
    assert!(json["trace"]["analytics"]["layer_stats"]["layer_count"] == 2);
}

#[test]
fn trace_gcode_format_csv_matches_to_csv_header() {
    let out = Command::new(bin())
        .args([
            "trace-gcode",
            sliced_sample().to_str().unwrap(),
            "--format",
            "csv",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        "window_index,start_time_s,end_time_s,print_time_s,travel_time_s,dwell_time_s,extruding_distance_mm,travel_distance_mm,extruded_volume_mm3,filament_mm,max_feedrate_mm_min,max_flow_mm3_s"
    );
    assert!(lines.next().is_some(), "at least one window row");
}

/// The window CSV shows no analytics, so `--analytics` beside `--format csv` must not change a byte —
/// and the CLI skips the analytics pass entirely rather than computing and discarding it.
#[test]
fn trace_gcode_format_csv_is_unchanged_by_the_analytics_flag() {
    let plain = Command::new(bin())
        .args([
            "trace-gcode",
            sliced_sample().to_str().unwrap(),
            "--format",
            "csv",
        ])
        .output()
        .unwrap();
    let with = Command::new(bin())
        .args([
            "trace-gcode",
            sliced_sample().to_str().unwrap(),
            "--format",
            "csv",
            "--analytics",
        ])
        .output()
        .unwrap();
    assert!(plain.status.success() && with.status.success());
    assert_eq!(
        plain.stdout, with.stdout,
        "--format csv output must be byte-identical with and without --analytics"
    );
}

#[test]
fn trace_gcode_rejects_a_non_positive_flow_outlier_k() {
    let out = Command::new(bin())
        .args([
            "trace-gcode",
            sliced_sample().to_str().unwrap(),
            "--analytics",
            "--flow-outlier-k",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("flow-outlier k"), "{stderr}");
}

#[test]
fn trace_gcode_format_layers_csv_implies_analytics() {
    // No `--analytics` flag — `--format layers-csv` is the only producer of rows and implies it.
    let out = Command::new(bin())
        .args([
            "trace-gcode",
            sliced_sample().to_str().unwrap(),
            "--format",
            "layers-csv",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        "layer_index,z_mm,segment_start,segment_end,print_time_s,travel_time_s,dwell_time_s,extruding_distance_mm,travel_distance_mm,extruded_volume_mm3,filament_mm,max_feedrate_mm_min,max_flow_mm3_s"
    );
    assert_eq!(lines.count(), 2, "two layer rows");
}

#[test]
fn trace_gcode_flow_outlier_k_without_analytics_is_a_usage_error() {
    let out = Command::new(bin())
        .args([
            "trace-gcode",
            sliced_sample().to_str().unwrap(),
            "--flow-outlier-k",
            "3.0",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--flow-outlier-k"));
}

/// Fixtures for the `review-batch` tests: one clean file, one gating file (bounds violation via
/// a tiny profile, mirroring `review_gcode_uses_profile_contracts_and_import_defaults`), plus a
/// path that doesn't exist.
struct BatchFixtures {
    dir: PathBuf,
    clean: PathBuf,
    gating: PathBuf,
    missing: PathBuf,
    profile: PathBuf,
}

impl BatchFixtures {
    fn new(tag: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "dry-cli-review-batch-{tag}-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let clean = dir.join("clean.gcode");
        std::fs::write(&clean, "M83\nG1 X0 Y0 Z0.2 F9000\nG1 X1 Y0 E0.05 F1200\n").unwrap();

        let gating = dir.join("gating.gcode");
        std::fs::write(&gating, "M83\nG1 X0 Y0 Z0.2 F9000\nG1 X10 E0.1 F1200\n").unwrap();

        let profile = dir.join("profile.json");
        std::fs::write(
            &profile,
            r#"{
              "version": 1,
              "name": "batch-bench",
              "machine": {
                "build_volume": [[0, 5], [0, 5], [0, 1]],
                "feedrate_range": [1, 5000]
              },
              "material": {
                "filament_diameter": 1.75,
                "max_volumetric_flow_mm3_s": 100
              },
              "process": {
                "line_width": 0.45,
                "layer_height": 0.2
              }
            }"#,
        )
        .unwrap();

        let missing = dir.join("does-not-exist.gcode");

        BatchFixtures {
            dir,
            clean,
            gating,
            missing,
            profile,
        }
    }
}

impl Drop for BatchFixtures {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn review_batch_exit_2_when_a_file_cannot_be_inspected() {
    let f = BatchFixtures::new("exit2");
    let out = Command::new(bin())
        .args([
            "review-batch",
            f.clean.to_str().unwrap(),
            f.gating.to_str().unwrap(),
            f.missing.to_str().unwrap(),
            "--profile",
            f.profile.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "an unreadable file must win over a gating one"
    );

    let batch: Value = serde_json::from_slice(&out.stdout).expect("valid ReviewBatch JSON");
    assert_eq!(batch["files_total"], 3);
    assert_eq!(batch["files_passed"], 1);
    assert_eq!(batch["files_failed"], 1);
    assert_eq!(batch["files_errored"], 1);
    let results = batch["results"].as_array().unwrap();
    assert_eq!(results.len(), 3, "the missing file did not abort the run");
    assert_eq!(results[0]["status"], "passed");
    assert!(results[0]["review"].is_object());
    assert_eq!(results[1]["status"], "failed");
    assert_eq!(results[2]["status"], "errored");
    assert!(results[2]["error"]
        .as_str()
        .unwrap()
        .contains("does-not-exist.gcode"));
    assert!(results[2]["review"].is_null());
    assert!(!batch["findings_by_rule"].as_array().unwrap().is_empty());
}

#[test]
fn review_batch_exit_1_when_every_file_is_inspected_but_one_fails() {
    let f = BatchFixtures::new("exit1");
    let out = Command::new(bin())
        .args([
            "review-batch",
            f.clean.to_str().unwrap(),
            f.gating.to_str().unwrap(),
            "--profile",
            f.profile.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let batch: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(batch["files_errored"], 0);
    assert_eq!(batch["files_failed"], 1);
}

#[test]
fn review_batch_exit_0_when_every_file_passes() {
    let f = BatchFixtures::new("exit0");
    let out = Command::new(bin())
        .args([
            "review-batch",
            f.clean.to_str().unwrap(),
            "--profile",
            f.profile.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let batch: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(batch["files_total"], 1);
    assert_eq!(batch["files_passed"], 1);
}

#[test]
fn review_batch_files_from_stdin_matches_positional() {
    let f = BatchFixtures::new("filesfrom");
    let positional = Command::new(bin())
        .args([
            "review-batch",
            f.clean.to_str().unwrap(),
            "--profile",
            f.profile.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(positional.status.success());

    let mut child = Command::new(bin())
        .args([
            "review-batch",
            "--files-from",
            "-",
            "--profile",
            f.profile.to_str().unwrap(),
            "--json",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write as _;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(f.clean.to_str().unwrap().as_bytes())
            .unwrap();
    }
    let via_stdin = child.wait_with_output().unwrap();
    assert!(
        via_stdin.status.success(),
        "{}",
        String::from_utf8_lossy(&via_stdin.stderr)
    );

    let a: Value = serde_json::from_slice(&positional.stdout).unwrap();
    let b: Value = serde_json::from_slice(&via_stdin.stdout).unwrap();
    assert_eq!(a["files_total"], b["files_total"]);
    assert_eq!(a["files_passed"], b["files_passed"]);
    assert_eq!(
        a["results"][0]["review"]["metrics"],
        b["results"][0]["review"]["metrics"]
    );
}

#[test]
fn review_batch_human_output_lists_each_file_and_a_rule_breakdown() {
    let f = BatchFixtures::new("human");
    let out = Command::new(bin())
        .args([
            "review-batch",
            f.clean.to_str().unwrap(),
            f.gating.to_str().unwrap(),
            "--profile",
            f.profile.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("review-batch: 2 file(s)"), "{text}");
    assert!(text.contains("PASS"), "{text}");
    assert!(text.contains("FAIL"), "{text}");
    assert!(text.contains("by rule:"), "{text}");
    assert!(text.contains("bounds"), "{text}");
}

#[test]
fn review_batch_out_writes_json_to_file() {
    let f = BatchFixtures::new("out");
    let out_file = f.dir.join("batch.json");
    let out = Command::new(bin())
        .args([
            "review-batch",
            f.clean.to_str().unwrap(),
            "--profile",
            f.profile.to_str().unwrap(),
            "--json",
            "--out",
            out_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(out.stdout.is_empty(), "written to --out, not stdout");
    let text = std::fs::read_to_string(&out_file).unwrap();
    let batch: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(batch["files_total"], 1);
}

/// A batch with nothing in it is a usage error, not an empty pass: `0` from `review-batch` means
/// "every file was inspected and passed", and no file is not the same claim.
#[test]
fn review_batch_with_no_files_is_a_usage_error() {
    let out = Command::new(bin()).args(["review-batch"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no files given"), "{stderr}");
}

/// An unreadable `--files-from` is a usage error (exit 2), unlike an unreadable *input* file — which
/// becomes an `errored` result and never aborts the batch. The list itself is the run's instructions:
/// without it there is no batch to report on.
#[test]
fn review_batch_unreadable_files_from_is_a_usage_error() {
    let f = BatchFixtures::new("filesfrom-missing");
    let missing_list = f.dir.join("no-such-list.txt");
    let out = Command::new(bin())
        .args([
            "review-batch",
            "--files-from",
            missing_list.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no-such-list.txt"), "{stderr}");
}

#[test]
fn rewrite_gcode_preserves_non_motion_source_lines() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-rewrite-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(
        &input,
        "; header\nM83\nG1 X0 Y0 Z0.2 F9000 ; move\nM104 S210\nG1 X10 E1.5 F1200\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["rewrite-gcode", input.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "rewrite-gcode failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines[0], "; header");
    assert_eq!(lines[1], "M83");
    assert_eq!(lines[2], "G21");
    assert_eq!(lines[3], "G90");
    assert_eq!(lines[4], "M83");
    assert!(lines[5].starts_with("G1 "));
    assert_eq!(lines[6], "M104 S210");
    assert_eq!(lines[7], "G21");
    assert_eq!(lines[8], "G90");
    assert_eq!(lines[9], "M83");
    assert!(lines[10].starts_with("G1 "));
}

#[test]
fn rewrite_gcode_normalizes_relative_xyz_before_rewritten_motion() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-rewrite-relative-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(&input, "G90\nG1 X0 F1200\nG91\nM83\nG1 X10 E1\nG1 X10 E1\n").unwrap();

    let out = Command::new(bin())
        .args(["rewrite-gcode", input.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "rewrite-gcode failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let relative = lines.iter().position(|line| line == "G91").unwrap();
    assert_eq!(lines[relative + 2], "G21");
    assert_eq!(lines[relative + 3], "G90");
    assert!(lines.iter().any(|line| line == "G1 X20 E1"), "{lines:?}");
}

/// Run `rewrite-gcode` on `source`; returns the output lines and stderr.
fn rewrite_lines(name: &str, source: &str, extra: &[&str]) -> (Vec<String>, String) {
    let input = std::env::temp_dir().join(format!("dry-cli-{name}-{}.gcode", std::process::id()));
    std::fs::write(&input, source).unwrap();
    let out = Command::new(bin())
        .args(["rewrite-gcode", input.to_str().unwrap()])
        .args(extra)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "rewrite-gcode failed: {stderr}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    (stdout.lines().map(str::to_owned).collect(), stderr)
}

#[test]
fn rewrite_gcode_keeps_a_cnc_cut_a_cut() {
    let source = "G21 G90 G17\nG0 X0 Y0 Z5\nG1 Z-2 F100\nG1 X50 F400\nG0 Z5\n";
    let profile = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/examples/profiles/mill-3axis-rs274.json"
    );
    for extra in [&[][..], &["--profile", profile][..]] {
        let (lines, _) = rewrite_lines("mill-cut", source, extra);
        for cut in ["G1 F100 Z-2", "G1 F400 X50"] {
            assert!(lines.iter().any(|line| line == cut), "{cut}: {lines:?}");
        }
        assert_eq!(
            lines.iter().filter(|line| line.starts_with("G0")).count(),
            2,
            "{lines:?}"
        );
    }
}

#[test]
fn rewrite_gcode_states_an_axis_again_after_homing() {
    let source = "G1 X5 Y5 Z10\nG28\nG1 Z10\nG1 X50 Y50\n";
    let (lines, _) = rewrite_lines("homing", source, &[]);
    let home = lines.iter().position(|line| line == "G28").unwrap();
    assert!(
        lines[home..].iter().any(|line| line == "G1 Z10"),
        "{lines:?}"
    );
}

#[test]
fn rewrite_gcode_sees_moves_beside_other_commands() {
    let profile = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/examples/profiles/mill-3axis-rs274.json"
    );
    let mill = ["--profile", profile, "--mode", "safe"];
    for (source, kept) in [
        // Dropping the retract sent the rapid across at Z-1.
        (
            "G0 X0 Y0 Z5\nG1 X1 F100\nZ-1 M8\nG0 Z5\nG0 X50\n",
            vec!["Z-1 M8", "G0 Z5", "G0 X50"],
        ),
        (
            "G0 X0 Y0 Z5 M3 S1000\nG1 Z-1 F100 M8\n",
            vec!["G0 X0 Y0 Z5 M3 S1000", "G1 Z-1 F100 M8"],
        ),
        (
            "G0 X0 Y0 Z5\nG81 X10 Y10 Z-5 R2 F100\nX20\nX30\nG80\nG0 Z5\n",
            vec!["G81 X10 Y10 Z-5 R2 F100", "X20", "X30", "G80", "G0 Z5"],
        ),
        (
            "G21 G90 G17\nG0 X0 Y0 Z5\nM38 G91\nG1 X5 F100\nG1 X9\n",
            vec!["M38 G91", "G1 X5 F100", "G1 X9"],
        ),
    ] {
        let (lines, _) = rewrite_lines("beside", source, &mill);
        let mut rest = lines.iter();
        for line in kept {
            assert!(rest.any(|written| written == line), "{line}: {lines:?}");
        }
    }
}

/// The IR has no place for these, so an emitted program would lack them. Import has to say so.
#[test]
fn import_gcode_names_what_the_ir_does_not_carry() {
    let input = std::env::temp_dir().join(format!("dry-cli-dropped-{}.nc", std::process::id()));
    std::fs::write(
        &input,
        "G0 X0 Y0 Z5\nG1 Z-1 F100 M8\nZ5 M9\nG81 X9 Z-5 R2\nX20\nG80\nG18\nG2 X30 Z5 I5 K0\n",
    )
    .unwrap();
    let out = Command::new(bin())
        .args(["import-gcode", input.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for command in [
        "line 2: M8",
        "line 3: M9",
        "line 4: G81",
        "line 5: X20",
        "line 8: G2",
    ] {
        assert!(stderr.contains(command), "{command}: {stderr}");
    }
    let toolpath: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // `Z5 M9` is a move; the hole at X20 and the XZ arc are not lines, and are not turned into any.
    let ends: Vec<_> = toolpath["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|segment| segment["end"][2].as_f64().unwrap())
        .collect();
    assert_eq!(ends, [5.0, -1.0, 5.0]);
}

#[test]
fn rewrite_gcode_keeps_a_relative_move_from_an_unknown_position() {
    let source = "G91\nM83\nG1 X10 E1 F1200\n";
    let (lines, stderr) = rewrite_lines("relative-unknown", source, &[]);
    assert_eq!(lines, ["G91", "M83", "G1 X10 E1 F1200"]);
    assert!(
        stderr.contains("1 of 1 motion lines kept as written"),
        "{stderr}"
    );
}

#[test]
fn rewrite_gcode_resets_preserved_flow_multiplier() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-rewrite-flow-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(&input, "M221 S90\nM83\nG1 X10 E1 F1200\n").unwrap();

    let out = Command::new(bin())
        .args(["rewrite-gcode", input.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "rewrite-gcode failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines[0], "M221 S90");
    assert!(lines.iter().any(|line| line == "M221 S100"), "{lines:?}");
    assert!(
        lines.iter().any(|line| line == "G1 F1200 X10 E0.9"),
        "{lines:?}"
    );
}

#[test]
fn ir_command_on_raw_gcode_gives_actionable_hint() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "dry-cli-gcode-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(
        &path,
        "; a slicer file\nG1 X10 Y0 Z0.2 E0.5 F1200\nG1 X20 E0.5\n",
    )
    .unwrap();

    // IR commands handed raw G-code must fail with a hint pointing at import/review (covering both the
    // eager `load` path and the streaming `load_streaming` path), not a raw JSON parse error.
    for cmd in ["emit", "simulate", "verify"] {
        let out = Command::new(bin()).arg(cmd).arg(&path).output().unwrap();
        assert!(!out.status.success(), "{cmd} on g-code should fail");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            err.contains("looks like raw G-code") && err.contains("import-gcode"),
            "{cmd} error was not actionable: {err}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn rewrite_gcode_absolute_e_realigns_after_preserved_g92() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-rewrite-absolute-e-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(&input, "M82\nG1 X10 E1 F1200\nG92 E0\nG1 X20 E1 F1200\n").unwrap();

    let out = Command::new(bin())
        .args(["rewrite-gcode", input.to_str().unwrap(), "--absolute-e"])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "rewrite-gcode --absolute-e failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let reset = lines.iter().rposition(|line| line == "G92 E0").unwrap();
    assert_eq!(lines[reset + 1..], ["G1 X20 E1"], "{lines:?}");
}

#[test]
fn rewrite_gcode_optimizes_each_motion_span_locally() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-rewrite-opt-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(
        &input,
        concat!(
            "; header\n",
            "G1 X0 Y0 Z0.2 F1000\n",
            "G1 X1 Y0 Z0.2\n",
            "G1 X2 Y0 Z0.2\n",
            "M104 S210\n",
            "G1 X2 Y1 Z0.2\n",
            "G1 X2 Y2 Z0.2\n",
        ),
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["rewrite-gcode", input.to_str().unwrap(), "--optimize"])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "rewrite-gcode --optimize failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines[0], "; header");
    assert!(lines.iter().any(|line| line == "M104 S210"));
    let motion_lines: Vec<_> = lines
        .iter()
        .filter(|line| {
            line.starts_with("G0 ")
                || line.starts_with("G1 ")
                || line.starts_with("G2 ")
                || line.starts_with("G3 ")
        })
        .collect();
    assert!(
        motion_lines.len() < 5,
        "span-local optimize should reduce motion lines: {lines:?}"
    );
}

/// NEW-2: `--reorder-travel` runs the aggressive pipeline, which *grows* the segment count (`z_hop`
/// replaces one travel with three, `coasting` splits the tail off a run). The summary line subtracted
/// two `usize`s in the reduction direction, so the command panicked with "attempt to subtract with
/// overflow" on 20 of the 28 frozen gallery designs — including this one, 401 → 1201 segments.
#[test]
fn optimize_reorder_travel_survives_a_pipeline_that_grows_the_toolpath() {
    let path = fixture("gallery", "spiral_vase");
    let out = Command::new(bin())
        .args(["optimize", "--reorder-travel", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    let summary = stderr.lines().next().unwrap_or_default();
    // the delta is signed: growth reads `+800`, not a wrapped `18446744073709550816`.
    assert!(
        summary.contains(" segments (+"),
        "a growing pipeline must report a positive delta: {summary}"
    );
}

#[test]
fn inspect_runs_and_reports() {
    let path = fixture("gcode", "stack3");
    let out = Command::new(bin())
        .arg("inspect")
        .arg(&path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("segments:") && text.contains("bbox:") && text.contains("peak flow:"));
}

#[test]
fn missing_file_exits_nonzero() {
    let out = Command::new(bin())
        .args(["emit", "/no/such/file.json"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn verify_runs_and_reports_findings() {
    let path = fixture("gcode", "square");

    // clean path with bounds should succeed
    let out = Command::new(bin())
        .args([
            "verify",
            path.to_str().unwrap(),
            "--bounds",
            "0,100,0,100,0,50",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("OK (no findings"), "{text}");
    // A clean run must also say what it covered, so a vacuous pass is distinguishable without
    // --json. `--bounds` is supplied here, so `bounds` is in force on top of the structural set.
    assert!(text.contains("segment(s) inspected"), "{text}");
    assert!(!text.contains("0 segment(s) inspected"), "{text}");
    // 12 always-on rules + `bounds`. `not-checked` is one of them (#411).
    assert!(text.contains("13 rule(s) in force"), "{text}");

    // out-of-bounds path should fail (non-zero exit code)
    let out_bad = Command::new(bin())
        .args(["verify", path.to_str().unwrap(), "--bounds", "0,5,0,5,0,5"])
        .output()
        .unwrap();
    assert!(!out_bad.status.success());
    let text_bad =
        String::from_utf8(out_bad.stderr).unwrap() + &String::from_utf8(out_bad.stdout).unwrap();
    assert!(text_bad.contains("bounds"));

    // speed-range bounds violation should fail
    let out_speed = Command::new(bin())
        .args([
            "verify",
            path.to_str().unwrap(),
            "--speed-range",
            "2000,5000",
        ])
        .output()
        .unwrap();
    assert!(!out_speed.status.success());
    let text_speed = String::from_utf8(out_speed.stderr).unwrap()
        + &String::from_utf8(out_speed.stdout).unwrap();
    assert!(text_speed.contains("speed"));
}

#[test]
fn verify_rejects_inverted_contract_ranges() {
    let path = fixture("gcode", "square");

    for (flag, value, expected) in [
        (
            "--bounds",
            "100,0,0,100,0,50",
            "bounds x lower bound must be <= upper bound",
        ),
        (
            "--speed-range",
            "9000,300",
            "speed range lower bound must be <= upper bound",
        ),
    ] {
        let output = Command::new(bin())
            .args(["verify", path.to_str().unwrap(), flag, value])
            .output()
            .unwrap();
        assert!(
            !output.status.success(),
            "{flag} accepted an inverted range"
        );
        let text =
            String::from_utf8(output.stderr).unwrap() + &String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(expected), "unexpected {flag} error: {text}");
    }
}

#[test]
fn review_gcode_max_retraction_distance_flag_fires_rule() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-retract-{}-{stamp}.gcode",
        std::process::id()
    ));
    // Relative E (M83): the `G1 E-5` is a pure retraction of 5 mm.
    std::fs::write(
        &input,
        "M83\nG1 X0 Y0 Z0.2 F1800\nG1 X10 E0.5 F1200\nG1 E-5 F1800\nG1 X20 F9000\n",
    )
    .unwrap();

    // Without the flag the 5 mm retraction is unconstrained → OK.
    let ok = Command::new(bin())
        .args(["review-gcode", input.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "no retraction contract → no finding: {}",
        String::from_utf8_lossy(&ok.stdout)
    );

    // With a 1 mm limit the 5 mm retraction trips the retraction-distance rule (non-zero exit).
    let bad = Command::new(bin())
        .args([
            "review-gcode",
            input.to_str().unwrap(),
            "--max-retraction-distance",
            "1",
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        !bad.status.success(),
        "--max-retraction-distance 1 should fail the 5 mm retraction"
    );
    let text = String::from_utf8(bad.stderr).unwrap() + &String::from_utf8(bad.stdout).unwrap();
    assert!(
        text.contains("retraction-distance"),
        "expected a retraction-distance finding, got: {text}"
    );
}

#[test]
fn forensics_gcode_detects_slicer_and_attributes_features() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let input = std::env::temp_dir().join(format!(
        "dry-cli-forensics-{}-{stamp}.gcode",
        std::process::id()
    ));
    std::fs::write(
        &input,
        ";Generated with Cura_SteamEngine 5.0\nM83\n;LAYER:0\nG1 Z0.2 F600\n;TYPE:WALL-OUTER\n\
         G1 X0 Y0 F9000\nG1 X20 Y0 E0.8 F1200\n;TYPE:FILL\nG1 X2 Y2 F9000\nG1 X18 Y18 E0.6 F1800\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["forensics-gcode", input.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&input);
    assert!(
        out.status.success(),
        "forensics-gcode failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid forensics JSON");
    assert_eq!(report["slicer"], "Cura");
    let features: Vec<&str> = report["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["feature"].as_str().unwrap())
        .collect();
    assert!(features.contains(&"outer-wall"), "{features:?}");
    assert!(features.contains(&"infill"), "{features:?}");
    assert_eq!(report["features"][0]["source"], "from-comment");
}

#[test]
fn import_printer_cfg_matches_golden() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/profiles");
    let out = Command::new(bin())
        .args([
            "import-printer-cfg",
            dir.join("klipper_voron.cfg").to_str().unwrap(),
            "--name",
            "voron",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "import-printer-cfg failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got: Value = serde_json::from_slice(&out.stdout).expect("valid profile JSON");
    let want: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("klipper_voron.expected.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(got, want, "imported profile must match the golden");
    assert_eq!(
        got["machine"]["kinematics"]["max_acceleration_mm_s2"],
        3000.0
    ); // sanity vs the fixture's max_accel
}

#[test]
fn generate_pocket_emits_a_framed_rs274_program() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let pid = std::process::id();
    let ir = std::env::temp_dir().join(format!("dry-cli-generate-pocket-{pid}-{stamp}.json"));
    let profile_path = std::env::temp_dir().join(format!(
        "dry-cli-generate-pocket-profile-{pid}-{stamp}.json"
    ));
    std::fs::write(
        &profile_path,
        r#"{
        "version": 1,
        "firmware": { "flavor": "rs274" },
        "machine": { "cnc": { "tool": 1, "spindle_rpm": 10000 } }
    }"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "generate",
            "pocket",
            "--shape",
            "rect",
            "--x",
            "0",
            "--y",
            "0",
            "--width",
            "60",
            "--height",
            "40",
            "--tool-diameter",
            "6",
            "--depth",
            "5",
            "--depth-per-pass",
            "2.5",
            "-o",
            ir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "generate pocket failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = Command::new(bin())
        .args([
            "emit",
            ir.to_str().unwrap(),
            "--format",
            "rs274",
            "--profile",
            profile_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&ir);
    let _ = std::fs::remove_file(&profile_path);
    assert!(
        out.status.success(),
        "emit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let gcode = String::from_utf8(out.stdout).unwrap();
    assert!(
        gcode.starts_with("G21 G17 G90\nG54\nT1 M6\nS10000 M3\n"),
        "got head: {}",
        &gcode[..gcode.len().min(120)]
    );
    assert!(gcode.trim_end().ends_with("M30"));
    assert!(!gcode.contains(" E"), "rs274 must carry no extruder words");
    assert!(gcode.contains("G0"), "safe-Z rapids must emit as G0");
}

#[test]
fn generate_pocket_circle_profile_mode() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let ring = std::env::temp_dir().join(format!(
        "dry-cli-generate-pocket-ring-{}-{stamp}.json",
        std::process::id()
    ));

    let out = Command::new(bin())
        .args([
            "generate",
            "pocket",
            "--shape",
            "circle",
            "--cx",
            "0",
            "--cy",
            "0",
            "--radius",
            "15",
            "--tool-diameter",
            "6",
            "--depth",
            "3",
            "--cut-mode",
            "profile",
            "-o",
            ring.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "generate pocket failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = Command::new(bin())
        .args(["emit", ring.to_str().unwrap(), "--format", "rs274"])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&ring);
    assert!(
        out.status.success(),
        "emit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let gcode = String::from_utf8(out.stdout).unwrap();
    assert!(
        gcode.contains("G3") || gcode.contains("G2"),
        "circle profile must emit arcs"
    );
}

#[test]
fn generate_pocket_rejects_oversized_tool() {
    let out = Command::new(bin())
        .args([
            "generate",
            "pocket",
            "--shape",
            "rect",
            "--x",
            "0",
            "--y",
            "0",
            "--width",
            "10",
            "--height",
            "10",
            "--tool-diameter",
            "12",
            "--depth",
            "1",
            "-o",
            "/dev/null",
        ])
        .output()
        .unwrap();
    // Must fail via the generator's own validation (die(), exit 2) and carry its real message —
    // not merely exit non-zero, which a panic (101) or a clap usage error would also satisfy and
    // which would hide a regression that turned validation into an unwrap() panic.
    assert_eq!(
        out.status.code(),
        Some(2),
        "expected the generator's validation error (exit 2), got: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("tool_diameter") && stderr.contains("does not fit"),
        "expected the pocket generator's oversized-tool message, got: {stderr}"
    );
}

/// A unique path under the temp dir, in the style the other CLI tests use.
fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "dry-cli-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

/// An IR whose *last* segment the emitter refuses: an arc with no explicit endpoint, which is a
/// full 360° circle on RS-274 rather than the no-op the missing words suggest.
fn ir_refused_at_the_last_segment() -> String {
    let good = |from: [f64; 3], to: [f64; 3]| {
        format!(
            r#"{{"start":[{},{},{}],"end":[{},{},{}],"travel":false,"speed":1200.0,"length":1.0,
                "volume":0.12,"filament":0.05,"width":0.4,"height":0.2,"kind":"line","centre":null,
                "clockwise":false,"temperature":null,"fan":null,"flow":null,"tool":null,
                "dwell_s":null,"orientation":null}}"#,
            from[0], from[1], from[2], to[0], to[1], to[2]
        )
    };
    let endpointless_arc = r#"{"start":[2.0,0.0,0.2],"end":[null,null,0.2],"travel":false,
        "speed":1200.0,"length":1.0,"volume":0.12,"filament":0.05,"width":0.4,"height":0.2,
        "kind":"arc","centre":[-1.0,0.0],"clockwise":false,"temperature":null,"fan":null,
        "flow":null,"tool":null,"dwell_s":null,"orientation":null}"#;
    format!(
        r#"{{"version":0,"segments":[{},{},{}]}}"#,
        good([0.0, 0.0, 0.2], [1.0, 0.0, 0.2]),
        good([1.0, 0.0, 0.2], [2.0, 0.0, 0.2]),
        endpointless_arc
    )
}

/// `emit_stream_to_writer` streams, and the refusal only surfaces at the *last* segment — so
/// writing straight into `--out` left a truncated but syntactically valid g-code program on disk
/// (under RS-274, one that has also lost its `M9`/`M5`/`M30` postamble) and then exited 2.
#[test]
fn emit_leaves_no_file_behind_when_the_program_is_refused() {
    let ir = temp_path("refused-ir.json");
    std::fs::write(&ir, ir_refused_at_the_last_segment()).unwrap();
    let out = temp_path("refused-out.gcode");

    let run = Command::new(bin())
        .args(["emit", ir.to_str().unwrap(), "-o", out.to_str().unwrap()])
        .output()
        .unwrap();

    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("arc segment needs an explicit end"));
    assert!(
        !out.exists(),
        "a refused program must not leave a truncated g-code file at {out:?}"
    );
    let partial = PathBuf::from(format!("{}.dry-partial", out.to_str().unwrap()));
    assert!(
        !partial.exists(),
        "the temporary program was not cleaned up"
    );

    // Test IRBCAM formats: refused on endpointless arc
    for (fmt, ext) in [("irbcam", "json"), ("irbcam-csv", "csv")] {
        let out_irb = temp_path(&format!("refused-out.{ext}"));
        let run_irb = Command::new(bin())
            .args([
                "emit",
                ir.to_str().unwrap(),
                "--format",
                fmt,
                "--irbcam-extrusion",
                "motion-only",
                "-o",
                out_irb.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(run_irb.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&run_irb.stderr).contains("full turn arc"));
        assert!(
            !out_irb.exists(),
            "refused {fmt} must not leave a file at {out_irb:?}"
        );
        let partial_irb = PathBuf::from(format!("{}.dry-partial", out_irb.to_str().unwrap()));
        assert!(
            !partial_irb.exists(),
            "temporary {fmt} program was not cleaned up"
        );
    }

    // Test APT format: refused on degenerate orientation at last segment
    let apt_refused_ir = temp_path("refused-apt-ir.json");
    let good_seg = |from: [f64; 3], to: [f64; 3]| {
        format!(
            r#"{{"start":[{},{},{}],"end":[{},{},{}],"travel":false,"speed":1200.0,"length":1.0,
                "volume":0.12,"filament":0.05,"width":0.4,"height":0.2,"kind":"line","centre":null,
                "clockwise":false,"temperature":null,"fan":null,"flow":null,"tool":null,
                "dwell_s":null,"orientation":null}}"#,
            from[0], from[1], from[2], to[0], to[1], to[2]
        )
    };
    let bad_seg = r#"{"start":[2.0,0.0,0.2],"end":[3.0,0.0,0.2],"travel":false,
        "speed":1200.0,"length":1.0,"volume":0.12,"filament":0.05,"width":0.4,"height":0.2,
        "kind":"line","centre":null,"clockwise":false,"temperature":null,"fan":null,
        "flow":null,"tool":null,"dwell_s":null,"orientation":[0.0,0.0,0.0]}"#;
    std::fs::write(
        &apt_refused_ir,
        format!(
            r#"{{"version":0,"segments":[{},{},{}]}}"#,
            good_seg([0.0, 0.0, 0.2], [1.0, 0.0, 0.2]),
            good_seg([1.0, 0.0, 0.2], [2.0, 0.0, 0.2]),
            bad_seg
        ),
    )
    .unwrap();
    let out_apt = temp_path("refused-out.apt");
    let run_apt = Command::new(bin())
        .args([
            "emit",
            apt_refused_ir.to_str().unwrap(),
            "--format",
            "apt",
            "-o",
            out_apt.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(run_apt.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run_apt.stderr).contains("apt-orientation-degenerate"));
    assert!(
        !out_apt.exists(),
        "refused apt must not leave a file at {out_apt:?}"
    );
    let partial_apt = PathBuf::from(format!("{}.dry-partial", out_apt.to_str().unwrap()));
    assert!(
        !partial_apt.exists(),
        "temporary apt program was not cleaned up"
    );

    let _ = std::fs::remove_file(&ir);
    let _ = std::fs::remove_file(&apt_refused_ir);
}

/// The `.stpnc` sidecar is a machining program too: it must not be written before the g-code
/// program it describes is known to be emittable.
#[test]
fn emit_step_nc_sidecar_is_not_written_for_a_refused_program() {
    let ir = temp_path("refused-step-nc-ir.json");
    std::fs::write(&ir, ir_refused_at_the_last_segment()).unwrap();
    let out = temp_path("refused-step-nc-out.gcode");
    let sidecar = temp_path("refused-sidecar.stpnc");

    let run = Command::new(bin())
        .args([
            "emit",
            ir.to_str().unwrap(),
            "--step-nc",
            sidecar.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(run.status.code(), Some(2));
    assert!(!out.exists(), "refused program left g-code at {out:?}");
    assert!(
        !sidecar.exists(),
        "refused program left a STEP-NC intent file at {sidecar:?}"
    );
    let sidecar_partial = PathBuf::from(format!("{}.dry-partial", sidecar.to_str().unwrap()));
    assert!(
        !sidecar_partial.exists(),
        "the sidecar's own temp file was not cleaned up"
    );
    let out_partial = PathBuf::from(format!("{}.dry-partial", out.to_str().unwrap()));
    assert!(
        !out_partial.exists(),
        "the g-code temp file was not cleaned up"
    );

    let _ = std::fs::remove_file(&ir);
}

/// The sidecar is staged to its own temp file *before* the g-code emits, so a failure to commit the
/// sidecar into place — after the g-code has already been committed — must not make it look like
/// nothing was written: the g-code at `--out` is complete and real, and exit 2 must say so.
#[test]
fn emit_step_nc_sidecar_commit_failure_reports_partial_success() {
    let path = fixture("gcode", "square");
    let out = temp_path("sidecar-atomic-out.gcode");
    // A directory at the sidecar's destination path makes the final `rename` fail deterministically
    // (EISDIR) without needing to simulate disk-full, while leaving the temp-file staging untouched.
    let sidecar_dir = temp_path("sidecar-atomic-blocked.stpnc");
    std::fs::create_dir(&sidecar_dir).unwrap();

    let run = Command::new(bin())
        .args([
            "emit",
            path.to_str().unwrap(),
            "--step-nc",
            sidecar_dir.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(run.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains(&format!("already written to {}", out.to_str().unwrap())),
        "exit 2 must say a complete g-code program was already written: {stderr}"
    );
    assert!(
        out.exists(),
        "the g-code that already committed must remain on disk"
    );
    let sidecar_partial = PathBuf::from(format!("{}.dry-partial", sidecar_dir.to_str().unwrap()));
    assert!(
        !sidecar_partial.exists(),
        "the sidecar temp file was not cleaned up after the failed commit"
    );
    let out_partial = PathBuf::from(format!("{}.dry-partial", out.to_str().unwrap()));
    assert!(
        !out_partial.exists(),
        "the g-code temp file was not cleaned up"
    );

    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_dir(&sidecar_dir);
}

/// The successful path still writes the whole program, sidecar included.
#[test]
fn emit_to_a_file_writes_the_whole_program() {
    let path = fixture("gcode", "square");
    let out = temp_path("emit-ok-out.gcode");
    let sidecar = temp_path("emit-ok-sidecar.stpnc");

    let run = Command::new(bin())
        .args([
            "emit",
            path.to_str().unwrap(),
            "--step-nc",
            sidecar.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );

    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let want: Vec<String> = doc["expected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    let got: Vec<String> = std::fs::read_to_string(&out)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(
        got, want,
        "`dry emit -o` must write the same program as stdout"
    );
    assert!(std::fs::read_to_string(&sidecar)
        .unwrap()
        .contains("<stepnc"));

    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&sidecar);
}

/// The committed `conformance/slicer-corpus/` files are genuine, unmodified OrcaSlicer output — see
/// `conformance/slicer-corpus/README.md` for why they carry no correctness authority. What *is* a
/// regression claim: they must keep importing without a hard parse error, with or without their
/// matching machine profile (`docs/25-slicer-corpus-baseline.md`'s basic regression claim). This test
/// needs no slicer binary — it runs `dry review-gcode` on files already sliced and committed to disk.
#[test]
fn slicer_corpus_files_import_cleanly() {
    let corpus_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/slicer-corpus");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(corpus_dir.join("MANIFEST.json")).unwrap())
            .expect("valid slicer-corpus MANIFEST.json");
    let files = manifest["files"].as_array().unwrap();
    assert!(!files.is_empty(), "MANIFEST.json lists no committed files");

    for entry in files {
        let name = entry["file"].as_str().unwrap();
        let path = corpus_dir.join(name);
        assert!(
            path.is_file(),
            "{name} listed in MANIFEST.json but missing on disk"
        );

        let out = Command::new(bin())
            .args(["review-gcode", path.to_str().unwrap(), "--json"])
            .output()
            .unwrap();
        // Not `out.status.success()`: exit code and "imported cleanly" are different
        // claims (the profiled branch below makes the same point) -- even with no
        // profile, `review-gcode` can in principle exit non-zero on findings while
        // still having produced a well-formed report. What this test actually
        // regresses is "still produces a report" (a hard parse failure writes no
        // JSON at all), so assert on the JSON structure directly.
        let report: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "{name} failed to import with no profile: {e}\nstderr: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
        assert!(
            report["findings"].is_array(),
            "{name} with no profile: no findings array in report"
        );

        if let Some(profile) = entry["matching_dry_profile"].as_str() {
            let profile_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(profile);
            let out = Command::new(bin())
                .args([
                    "review-gcode",
                    path.to_str().unwrap(),
                    "--profile",
                    profile_path.to_str().unwrap(),
                    "--json",
                ])
                .output()
                .unwrap();
            // Not `out.status.success()`: a matched profile is expected to raise error-severity
            // findings against these deliberately conservative example profiles
            // (`docs/25-slicer-corpus-baseline.md`'s profile-mismatch classification), which makes
            // `review-gcode` exit non-zero on a *successful* import. The regression claim here is
            // "still imports and produces a report" (a hard parse failure writes no JSON at all —
            // see the prior probe this corpus fixed), not "raises no findings".
            let report: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
                panic!(
                    "{name} failed to import with profile {profile}: {e}\nstderr: {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            });
            assert!(
                report["findings"].is_array(),
                "{name} with profile {profile}: no findings array in report"
            );
        }
    }
}

/// `MANIFEST.json`'s `sha256` field is a provenance/integrity claim ("this is the exact byte content
/// that was reviewed and classified in `docs/25-slicer-corpus-baseline.md`") that was never actually
/// checked by any test -- a corrupted or silently re-sliced file would pass
/// `slicer_corpus_files_import_cleanly` above as long as it still imported. This guards the claim
/// directly: hash every committed file and compare against its manifest entry.
#[test]
fn slicer_corpus_manifest_sha256_matches_committed_files() {
    use sha2::{Digest, Sha256};

    let corpus_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/slicer-corpus");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(corpus_dir.join("MANIFEST.json")).unwrap())
            .expect("valid slicer-corpus MANIFEST.json");
    let files = manifest["files"].as_array().unwrap();
    assert!(!files.is_empty(), "MANIFEST.json lists no committed files");

    for entry in files {
        let name = entry["file"].as_str().unwrap();
        let expected = entry["sha256"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: MANIFEST.json entry has no sha256 field"));
        let path = corpus_dir.join(name);
        let bytes = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{name} listed in MANIFEST.json but unreadable: {e}"));
        let actual = format!("{:x}", Sha256::digest(&bytes));
        assert_eq!(
            actual, expected,
            "{name}: committed file's sha256 does not match MANIFEST.json (file was re-sliced, \
             corrupted, or the manifest is stale -- re-freeze deliberately if the content change \
             was intended)"
        );
    }
}

/// `dry check` must not report compatibility it did not measure.
///
/// `CompatibilityReport::compatible` is false only for Error-severity findings, and the two limits
/// this subcommand advertises — `--max-feedrate` and `--max-spindle-rpm` — only ever produce
/// Warnings. So the human-readable branch printed "fully compatible with machine limits" while the
/// `--json` branch beside it listed a feedrate thirty times the machine maximum.
mod check_reports_what_it_measured {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A single segment far outside any sane feedrate or spindle ceiling.
    fn excessive_ir() -> PathBuf {
        // Unique by construction, not by luck. The clock alone collided: `process::id()` is the
        // *same* for every test in one binary, so it discriminates nothing here, and `as_nanos()`
        // reports whatever resolution the platform clock actually has — microseconds on macOS — so
        // the two tests in this module started inside one tick often enough to share a path and
        // delete each other's fixture roughly half the time. A monotonic counter cannot collide.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "dry-check-{}-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(
            &path,
            r#"{"segments":[{"kind":"line","start":[0.0,0.0,0.2],"end":[10.0,0.0,0.2],
               "speed":90000.0,"length":10.0,"volume":1.2,"filament":0.5,"travel":false,
               "power":40000.0}]}"#,
        )
        .unwrap();
        path
    }

    #[test]
    fn warning_findings_are_reported_not_reported_as_compatible() {
        let ir = excessive_ir();
        let out = Command::new(bin())
            .args([
                "check",
                ir.to_str().unwrap(),
                "--max-feedrate",
                "3000",
                "--max-spindle-rpm",
                "12000",
            ])
            .output()
            .expect("run dry check");

        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );

        assert!(
            !combined.contains("fully compatible"),
            "must not claim full compatibility while holding findings:\n{combined}"
        );
        assert!(
            combined.contains("EXCEEDS_MAX_FEEDRATE"),
            "the measured feedrate violation must be visible:\n{combined}"
        );
        assert!(
            combined.contains("EXCEEDS_MAX_SPINDLE_RPM"),
            "the measured spindle violation must be visible:\n{combined}"
        );
        // Exit status is deliberately unchanged: a warning is advisory, so callers gating on the
        // exit code keep their current behaviour. What changed is that it is no longer invisible.
        assert!(out.status.success(), "a warning must not fail the gate");

        let _ = std::fs::remove_file(&ir);
    }

    #[test]
    fn the_all_clear_names_only_the_limits_actually_supplied() {
        let ir = excessive_ir();

        // With no optional limits, only the envelope is checked — saying more would be the same
        // overclaim in a quieter form.
        let out = Command::new(bin())
            .args(["check", ir.to_str().unwrap()])
            .output()
            .expect("run dry check");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(
            stdout.contains("envelope"),
            "must name the envelope: {stdout}"
        );
        assert!(
            !stdout.contains("max feedrate") && !stdout.contains("max spindle"),
            "must not imply it checked limits nobody supplied: {stdout}"
        );

        // Supplied and satisfied: both are named.
        let out = Command::new(bin())
            .args([
                "check",
                ir.to_str().unwrap(),
                "--max-feedrate",
                "200000",
                "--max-spindle-rpm",
                "60000",
            ])
            .output()
            .expect("run dry check");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(stdout.starts_with("OK:"), "expected an all-clear: {stdout}");
        assert!(
            stdout.contains("max feedrate") && stdout.contains("max spindle rpm"),
            "{stdout}"
        );

        let _ = std::fs::remove_file(&ir);
    }
}

/// `dry emit --five-axis` falls back to the reference `Bc` machine and the SDKs to `Ab`. All G-code with
/// rotary words is refused for now (#386), and the message names the model, so the difference still shows.
#[test]
fn five_axis_default_differs_from_the_sdks_and_both_models_refuse() {
    let input = fixture("vectors/five_axis_drape", "input");
    for (flags, model) in [(&[][..], "B/C"), (&["--rotary-axes", "ab"], "A/B")] {
        let out = Command::new(bin())
            .args(["emit", input.to_str().unwrap(), "--five-axis"])
            .args(flags)
            .output()
            .expect("run dry emit");
        assert!(!out.status.success() && out.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!("5-axis {model} output is disabled")),
            "{stderr}"
        );
    }
}

/// `dry generate tpms` — the CLI surface TPMS never had.
///
/// TPMS reached wasm, PyO3 and the TS SDK (H1.4 called it "the most-exposed generator") while the
/// string `tpms` did not appear in the CLI at all, and `dry generate` carried only `pocket`. Nothing
/// noticed until `conformance/capability-parity.toml` started asserting the table.
mod generate_tpms {
    use super::*;

    fn bundle_path(tag: &str, body: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "dry-cli-tpms-{tag}-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&path, body).unwrap();
        path
    }

    const BUNDLE: &str =
        r#"{"surface":"gyroid","cellSize":12,"cellsX":2,"cellsY":2,"cellsZ":1,"layerHeight":0.3}"#;

    #[test]
    fn generates_resolvable_ir_and_agrees_between_a_file_and_stdin() {
        let path = bundle_path("ok", BUNDLE);
        let from_file = Command::new(bin())
            .args(["generate", "tpms", "--options", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            from_file.status.success(),
            "generate tpms failed: {}",
            String::from_utf8_lossy(&from_file.stderr)
        );

        // The IR must be real and resolvable, not merely well-formed JSON.
        let tp =
            dry_core::Toolpath::from_json(&String::from_utf8(from_file.stdout.clone()).unwrap())
                .expect("the emitted IR must parse as Dry IR");
        assert!(
            tp.segments.len() > 100,
            "a 2x2x1 gyroid should produce real geometry, got {} segments",
            tp.segments.len()
        );

        // `--options -` reads the same bundle from stdin; the two paths must not diverge.
        let mut child = Command::new(bin())
            .args(["generate", "tpms"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(BUNDLE.as_bytes())
            .unwrap();
        let from_stdin = child.wait_with_output().unwrap();
        assert!(from_stdin.status.success());
        assert_eq!(
            from_file.stdout, from_stdin.stdout,
            "the file and stdin paths must produce identical IR"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn refuses_a_bad_bundle_naming_what_is_wrong() {
        // An unknown surface is a deserialize refusal that lists the accepted names.
        let path = bundle_path("surface", r#"{"surface":"not-a-surface"}"#);
        let out = Command::new(bin())
            .args(["generate", "tpms", "--options", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("invalid tpms options"), "{err}");
        assert!(
            err.contains("gyroid"),
            "the refusal must list the accepted surfaces: {err}"
        );
        let _ = std::fs::remove_file(&path);

        // An out-of-domain option is refused by the generator, naming the option the caller set.
        let path = bundle_path("cell", r#"{"cellSize":-5}"#);
        let out = Command::new(bin())
            .args(["generate", "tpms", "--options", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("cellSize"), "{err}");
        let _ = std::fs::remove_file(&path);
    }
}

/// `dry generate brep|drape|lathe-facing|lathe-turning` — the generator surfaces the CLI lacked.
///
/// Each of these was reachable from Python, wasm and TypeScript while having no CLI surface at all;
/// `conformance/capability-parity.toml` now records every cell and fails when one drifts.
mod generate_surfaces {
    use super::*;

    fn tmp(tag: &str, ext: &str, body: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "dry-cli-gen-{tag}-{}-{}.{ext}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&path, body).unwrap();
        path
    }

    fn ir_of(out: &std::process::Output) -> dry_core::Toolpath {
        assert!(
            out.status.success(),
            "command failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        dry_core::Toolpath::from_json(&String::from_utf8(out.stdout.clone()).unwrap())
            .expect("stdout must be Dry IR")
    }

    const STEP: &str = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=CYLINDRICAL_SURFACE('c',#2,12.0);\nENDSEC;\nEND-ISO-10303-21;\n";
    const PLANE_OBJ: &str = "v 0 0 5\nv 40 0 5\nv 40 40 5\nv 0 40 5\nf 1 2 3\nf 1 3 4\n";

    #[test]
    fn brep_refuses_step_slicing_and_writes_nothing() {
        let step = tmp("brep", "step", STEP);
        let ir = step.with_extension("json");
        let out = Command::new(bin())
            .args(["generate", "brep", "--step", step.to_str().unwrap()])
            .args([
                "--z-start",
                "2",
                "--z-end",
                "10",
                "--layer-height",
                "2",
                "-o",
            ])
            .arg(&ir)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("STEP slicing is disabled"), "{err}");
        assert!(err.contains("#402"), "{err}");
        assert!(!ir.exists(), "a refusal writes no file");
        let _ = std::fs::remove_file(&step);
    }

    #[test]
    fn drape_projects_over_a_mesh_and_refuses_what_it_cannot_read() {
        let mesh = tmp("drape", "obj", PLANE_OBJ);
        let out = Command::new(bin())
            .args([
                "generate",
                "drape",
                "--mesh",
                mesh.to_str().unwrap(),
                "--stepover",
                "5",
                "--resolution",
                "2",
            ])
            .output()
            .unwrap();
        assert!(ir_of(&out).segments.len() > 10);

        // An unknown pattern must name the accepted ones, not fall back to a default.
        let bad = Command::new(bin())
            .args([
                "generate",
                "drape",
                "--mesh",
                mesh.to_str().unwrap(),
                "--pattern",
                "spirograph",
            ])
            .output()
            .unwrap();
        assert!(!bad.status.success());
        let err = String::from_utf8_lossy(&bad.stderr);
        assert!(err.contains("unknown drape pattern"), "{err}");
        assert!(
            err.contains("raster-x"),
            "the refusal must list the patterns: {err}"
        );

        // The mesh format is chosen by extension, so an unreadable one is refused up front rather
        // than being misparsed as an ASCII STL.
        let wrong = tmp("drape-ext", "txt", PLANE_OBJ);
        let bad = Command::new(bin())
            .args(["generate", "drape", "--mesh", wrong.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!bad.status.success());
        assert!(
            String::from_utf8_lossy(&bad.stderr).contains("expected a .stl or .obj"),
            "{}",
            String::from_utf8_lossy(&bad.stderr)
        );

        let _ = std::fs::remove_file(&mesh);
        let _ = std::fs::remove_file(&wrong);
    }

    /// Facing and turning are separate subcommands because their parameters genuinely differ; a
    /// merged flag set would describe neither engine call. Both are refused (#386).
    #[test]
    fn lathe_facing_and_turning_are_distinct_and_both_refuse() {
        for args in [
            &["lathe-facing", "--stock-diameter", "50", "--passes", "3"][..],
            &[
                "lathe-turning",
                "--raw-diameter",
                "50",
                "--cut-length",
                "45",
            ],
        ] {
            let out = Command::new(bin())
                .arg("generate")
                .args(args)
                .output()
                .unwrap();
            assert!(!out.status.success() && out.stdout.is_empty(), "{args:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr)
                    .contains("lathe facing and turning are disabled"),
                "{args:?}"
            );
        }

        // `--raw-diameter` belongs to turning alone; facing must reject it rather than ignore it.
        let crossed = Command::new(bin())
            .args(["generate", "lathe-facing", "--raw-diameter", "50"])
            .output()
            .unwrap();
        assert!(
            !crossed.status.success()
                && String::from_utf8_lossy(&crossed.stderr).contains("unexpected argument"),
            "facing must not accept a turning-only flag"
        );
    }
}

#[test]
fn import_apt_and_emit_irbcam_and_apt() {
    let apt_src = r#"PARTNO / TURBINE_BLADE
MACHIN / KUKA_KR16
UNITS / MM
LOADTL / 3
SPINDL / RPM, 12000, CLW
FEDRAT / MMPM, 2400.0
MULTAX / ON
RAPID
GOTO / 10.0, 20.0, 30.0, 0.0, 0.0, 1.0
GOTO / 15.0, 25.0, 35.0, 0.0, 0.707107, 0.707107
FINI
"#;
    let apt_file = temp_path("test-blade.apt");
    std::fs::write(&apt_file, apt_src).unwrap();
    let ir_file = temp_path("test-blade.ir.json");

    // 1. Test `dry import-apt`
    let run_import = Command::new(bin())
        .args([
            "import-apt",
            apt_file.to_str().unwrap(),
            "-o",
            ir_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_import.status.success(),
        "import-apt failed: {}",
        String::from_utf8_lossy(&run_import.stderr)
    );
    assert!(ir_file.exists());

    let ir_content = std::fs::read_to_string(&ir_file).unwrap();
    let tp: dry_core::Toolpath = serde_json::from_str(&ir_content).unwrap();
    assert_eq!(tp.segments.len(), 2);
    assert!(tp.segments[0].travel);
    assert!(!tp.segments[1].travel);
    assert_eq!(tp.segments[0].tool, Some(3));
    assert_eq!(tp.segments[0].power, Some(12000.0));
    assert_eq!(tp.segments[1].speed.value(), 2400.0);

    // 2. Test `dry review-apt` human output
    let run_review = Command::new(bin())
        .args(["review-apt", apt_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(run_review.status.success());
    let stdout_review = String::from_utf8_lossy(&run_review.stdout);
    assert!(stdout_review.contains("review-apt:"));
    assert!(stdout_review.contains("segments:  2"));

    // 3. Test `dry review-apt --json`
    let run_review_json = Command::new(bin())
        .args(["review-apt", apt_file.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(run_review_json.status.success());
    let report: dry_core::ReviewReport = serde_json::from_slice(&run_review_json.stdout).unwrap();
    assert_eq!(report.error_count, 0);
    assert_eq!(report.segments, 2);

    // 4. Test `dry emit --format irbcam` (JSON)
    let irb_json_file = temp_path("test-blade.irbcam.json");
    let run_emit_irb = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "irbcam",
            "--irbcam-spin-deg",
            "15.0",
            "--irbcam-rapid",
            "minus-one",
            "-o",
            irb_json_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_emit_irb.status.success(),
        "emit irbcam failed: {}",
        String::from_utf8_lossy(&run_emit_irb.stderr)
    );
    let stderr_irb = String::from_utf8_lossy(&run_emit_irb.stderr);
    assert!(stderr_irb.contains("irbcam: 2 target(s)"));
    let irb_json_str = std::fs::read_to_string(&irb_json_file).unwrap();
    assert!(irb_json_str.contains("\"targets\": ["));
    assert!(irb_json_str.contains("\"toolNumber\":"));
    assert!(irb_json_str.contains("\"spindleSpeed\":"));

    // 5. Test `dry emit --format irbcam-csv`
    let irb_csv_file = temp_path("test-blade.irbcam.csv");
    let run_emit_csv = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "irbcam-csv",
            "-o",
            irb_csv_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run_emit_csv.status.success());
    let irb_csv_str = std::fs::read_to_string(&irb_csv_file).unwrap();
    let lines: Vec<&str> = irb_csv_str.trim().lines().collect();
    assert_eq!(lines[0], "x,y,z,rz1,ry,rz2,velocity,type");
    assert_eq!(lines.len(), 3); // header + 2 targets

    // 6. Test `dry emit --format apt`
    let apt_out_file = temp_path("test-blade-out.apt");
    let run_emit_apt = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "apt",
            "--apt-partno",
            "RE_EMITTED",
            "--apt-machin",
            "ROBOT_CELL",
            "-o",
            apt_out_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run_emit_apt.status.success());
    let apt_out_str = std::fs::read_to_string(&apt_out_file).unwrap();
    assert!(apt_out_str.contains("PARTNO / RE_EMITTED"));
    assert!(apt_out_str.contains("MACHIN / ROBOT_CELL"));
    assert!(apt_out_str.contains("LOADTL / 3"));
    assert!(apt_out_str.contains("SPINDL / RPM, 12000.000000, CLW"));
    assert!(apt_out_str.contains("FEDRAT / MMPM, 2400.000000"));
    assert!(apt_out_str.contains("GOTO /"));
    assert!(apt_out_str.contains("FINI"));

    let _ = std::fs::remove_file(&apt_file);
    let _ = std::fs::remove_file(&ir_file);
    let _ = std::fs::remove_file(&irb_json_file);
    let _ = std::fs::remove_file(&irb_csv_file);
    let _ = std::fs::remove_file(&apt_out_file);
}

#[test]
fn import_apt_options_units_and_unknown_words() {
    // 1. Missing UNITS/ without --assume-units fails
    let no_units_apt = "GOTO / 10.0, 20.0, 30.0\nFINI\n";
    let f1 = temp_path("no-units.apt");
    std::fs::write(&f1, no_units_apt).unwrap();
    let run1 = Command::new(bin())
        .args(["import-apt", f1.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(run1.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run1.stderr).contains("motion statement requires UNITS"));

    // 2. With --assume-units inches, coordinates scale by 25.4
    let out_ir = temp_path("inch-ir.json");
    let run2 = Command::new(bin())
        .args([
            "import-apt",
            f1.to_str().unwrap(),
            "--assume-units",
            "inches",
            "-o",
            out_ir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run2.status.success());
    let tp: dry_core::Toolpath =
        serde_json::from_str(&std::fs::read_to_string(&out_ir).unwrap()).unwrap();
    assert_eq!(tp.segments.len(), 1);
    assert!((tp.segments[0].end[0].unwrap().value() - 254.0).abs() < 1e-4);

    // 3. Unknown major words fail with major-word-unknown
    let unknown_word_apt = "UNITS / MM\nCUSTOMOP / 1, 2, 3\nGOTO / 10.0, 20.0, 30.0\nFINI\n";
    let f2 = temp_path("unknown-word.apt");
    std::fs::write(&f2, unknown_word_apt).unwrap();
    let run3 = Command::new(bin())
        .args([
            "import-apt",
            f2.to_str().unwrap(),
            "--unknown-major-words",
            "refuse",
        ])
        .output()
        .unwrap();
    assert_eq!(run3.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run3.stderr).contains("major-word-unknown"));

    // Review report shows unmodeled-apt finding for inert statements (like COOLNT)
    let unmodeled_apt = "UNITS / MM\nCOOLNT / ON\nGOTO / 10.0, 20.0, 30.0\nFINI\n";
    let f3 = temp_path("unmodeled-coolnt.apt");
    std::fs::write(&f3, unmodeled_apt).unwrap();
    let run5 = Command::new(bin())
        .args(["review-apt", f3.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(run5.status.success());
    let report: dry_core::ReviewReport = serde_json::from_slice(&run5.stdout).unwrap();
    assert!(report.findings.iter().any(|f| f.rule == "unmodeled-apt"));

    let _ = std::fs::remove_file(&f1);
    let _ = std::fs::remove_file(&out_ir);
    let _ = std::fs::remove_file(&f2);
    let _ = std::fs::remove_file(&f3);
}

#[test]
fn emit_irbcam_dwell_and_strict_mode() {
    let dwell_apt = "UNITS / MM\nFEDRAT / MMPM, 1000\nGOTO / 10.0, 10.0, 10.0\nDELAY / 2.0\nGOTO / 20.0, 20.0, 10.0\nFINI\n";
    let apt_file = temp_path("dwell.apt");
    std::fs::write(&apt_file, dwell_apt).unwrap();
    let ir_file = temp_path("dwell.ir.json");
    Command::new(bin())
        .args([
            "import-apt",
            apt_file.to_str().unwrap(),
            "-o",
            ir_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    // Default: --irbcam-dwell refuse => exits 2
    let out_fail = temp_path("dwell-fail.json");
    let run_refuse = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "irbcam",
            "-o",
            out_fail.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(run_refuse.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run_refuse.stderr).contains("irbcam-dwell-unrepresentable"));
    assert!(!out_fail.exists());

    // With --irbcam-dwell drop => succeeds with exit 0 and warning on stderr
    let out_drop = temp_path("dwell-drop.json");
    let run_drop = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "irbcam",
            "--irbcam-dwell",
            "drop",
            "-o",
            out_drop.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(run_drop.status.code(), Some(0));
    assert!(out_drop.exists());
    let stderr_drop = String::from_utf8_lossy(&run_drop.stderr);
    assert!(stderr_drop.contains("warning [irbcam-declared-loss]: 1 dwell(s) dropped"));

    // With --irbcam-dwell drop AND --irbcam-strict => exits 1 due to declared loss
    let out_strict = temp_path("dwell-strict.json");
    let run_strict = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "irbcam",
            "--irbcam-dwell",
            "drop",
            "--irbcam-strict",
            "-o",
            out_strict.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(run_strict.status.code(), Some(1));

    let _ = std::fs::remove_file(&apt_file);
    let _ = std::fs::remove_file(&ir_file);
    let _ = std::fs::remove_file(&out_drop);
    let _ = std::fs::remove_file(&out_strict);
}

#[test]
fn emit_opentoolpath_package_and_validate() {
    let ir_json = r#"{
        "schema": "dry/toolpath/v0",
        "meta": {"generator": "dry-test", "units": "mm"},
        "segments": [
            {
                "start": [0.0, 0.0, 0.0],
                "end": [10.0, 20.0, 0.0],
                "travel": false,
                "speed": 1200.0,
                "length": 22.36068,
                "volume": 2.236,
                "filament": 1.118,
                "width": 0.4,
                "height": 0.2,
                "kind": "line",
                "tool": 1,
                "orientation": [0.0, 0.0, 1.0]
            },
            {
                "start": [10.0, 20.0, 0.0],
                "end": [30.0, 20.0, 5.0],
                "travel": false,
                "speed": 1500.0,
                "length": 20.6155,
                "volume": 2.061,
                "filament": 1.03,
                "width": 0.4,
                "height": 0.2,
                "kind": "line",
                "tool": 2,
                "orientation": [0.0, 0.0, 1.0]
            }
        ]
    }"#;
    let ir_file = temp_path("otp_input.json");
    std::fs::write(&ir_file, ir_json).unwrap();
    let otp_out = temp_path("output.otp");

    let run_emit = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "otp",
            "--otp-domain",
            "additive",
            "--otp-sub-type",
            "fff_multi_material",
            "--otp-description",
            "Integration test package",
            "-o",
            otp_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert!(
        run_emit.status.success(),
        "dry emit --format otp failed: {}",
        String::from_utf8_lossy(&run_emit.stderr)
    );
    assert!(otp_out.exists());

    let validator_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/validate_otp.py");
    let run_val = Command::new("python3")
        .args([validator_path.to_str().unwrap(), otp_out.to_str().unwrap()])
        .output()
        .expect("validate_otp.py execution");

    assert!(
        run_val.status.success(),
        "tools/validate_otp.py failed: {}\nstdout: {}",
        String::from_utf8_lossy(&run_val.stderr),
        String::from_utf8_lossy(&run_val.stdout)
    );

    // Test payload formats: dry0 and dry1
    for fmt in ["dry0", "dry1"] {
        let fmt_out = temp_path(&format!("output_{fmt}.otp"));
        let run_fmt = Command::new(bin())
            .args([
                "emit",
                ir_file.to_str().unwrap(),
                "--format",
                "otp",
                "--otp-payload-format",
                fmt,
                "-o",
                fmt_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();

        assert!(
            run_fmt.status.success(),
            "dry emit --format otp --otp-payload-format {fmt} failed: {}",
            String::from_utf8_lossy(&run_fmt.stderr)
        );

        let run_val_fmt = Command::new("python3")
            .args([validator_path.to_str().unwrap(), fmt_out.to_str().unwrap()])
            .output()
            .expect("validate_otp.py execution");

        assert!(
            run_val_fmt.status.success(),
            "tools/validate_otp.py failed on {fmt}: {}\nstdout: {}",
            String::from_utf8_lossy(&run_val_fmt.stderr),
            String::from_utf8_lossy(&run_val_fmt.stdout)
        );

        let _ = std::fs::remove_file(&fmt_out);
    }

    let _ = std::fs::remove_file(&ir_file);
    let _ = std::fs::remove_file(&otp_out);
}

#[test]
fn emit_opentoolpath_cli_flags_coverage() {
    let ir_json = r#"{
        "schema": "dry/toolpath/v0",
        "meta": {"generator": "dry-test", "units": "mm"},
        "segments": [
            {
                "start": [0.0, 0.0, 0.0],
                "end": [10.0, 20.0, 0.0],
                "travel": false,
                "speed": 1200.0,
                "length": 22.36068,
                "volume": 2.236,
                "filament": 1.118,
                "width": 0.4,
                "height": 0.2,
                "kind": "line",
                "tool": 1,
                "orientation": [0.0, 0.0, 1.0]
            }
        ]
    }"#;
    let ir_file = temp_path("otp_flags_input.json");
    std::fs::write(&ir_file, ir_json).unwrap();

    // 1. Alias --format opentoolpath with --otp-conformance strict
    let otp_out_1 = temp_path("flags_1.otp");
    let run_1 = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "opentoolpath",
            "--otp-domain",
            "subtractive",
            "--otp-sub-type",
            "milling_5axis",
            "--otp-description",
            "5-axis milling test",
            "--otp-conformance",
            "strict",
            "-o",
            otp_out_1.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run_1.status.success());
    assert!(otp_out_1.exists());

    // 2. Conformance relaxed with robotics domain
    let otp_out_2 = temp_path("flags_2.otp");
    let run_2 = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "otp",
            "--otp-domain",
            "robotics",
            "--otp-sub-type",
            "robot_machining",
            "--otp-conformance",
            "relaxed",
            "-o",
            otp_out_2.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run_2.status.success());
    assert!(otp_out_2.exists());

    // Validate both with validate_otp.py
    let validator_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/validate_otp.py");
    for path in [&otp_out_1, &otp_out_2] {
        let run_val = Command::new("python3")
            .args([validator_path.to_str().unwrap(), path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(run_val.status.success());
    }

    let _ = std::fs::remove_file(&ir_file);
    let _ = std::fs::remove_file(&otp_out_1);
    let _ = std::fs::remove_file(&otp_out_2);
}

#[test]
fn emit_opentoolpath_stdout_and_step_nc() {
    let ir_json = r#"{
        "schema": "dry/toolpath/v0",
        "meta": {"generator": "dry-test", "units": "mm"},
        "segments": [
            {
                "start": [0.0, 0.0, 0.0],
                "end": [10.0, 20.0, 0.0],
                "travel": false,
                "speed": 1200.0,
                "length": 22.36068,
                "volume": 2.236,
                "filament": 1.118,
                "width": 0.4,
                "height": 0.2,
                "kind": "line",
                "tool": 1,
                "orientation": [0.0, 0.0, 1.0]
            }
        ]
    }"#;
    let ir_file = temp_path("otp_stdout_input.json");
    std::fs::write(&ir_file, ir_json).unwrap();

    // 1. Emit OTP to stdout
    let run_stdout = Command::new(bin())
        .args(["emit", ir_file.to_str().unwrap(), "--format", "otp"])
        .output()
        .unwrap();
    assert!(run_stdout.status.success());
    assert!(run_stdout.stdout.starts_with(b"PK\x03\x04"));

    // 2. Emit OTP with --step-nc and -o
    let otp_step_out = temp_path("step_out.otp");
    let step_nc_path = temp_path("toolpath.21");
    let run_step = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "otp",
            "--step-nc",
            step_nc_path.to_str().unwrap(),
            "-o",
            otp_step_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run_step.status.success());
    assert!(otp_step_out.exists());
    assert!(step_nc_path.exists());

    // 3. Emit OTP with --step-nc without -o (stdout)
    let step_nc_stdout = temp_path("toolpath_stdout.21");
    let run_step_stdout = Command::new(bin())
        .args([
            "emit",
            ir_file.to_str().unwrap(),
            "--format",
            "otp",
            "--step-nc",
            step_nc_stdout.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run_step_stdout.status.success());
    assert!(run_step_stdout.stdout.starts_with(b"PK\x03\x04"));
    assert!(step_nc_stdout.exists());

    let _ = std::fs::remove_file(&ir_file);
    let _ = std::fs::remove_file(&otp_step_out);
    let _ = std::fs::remove_file(&step_nc_path);
    let _ = std::fs::remove_file(&step_nc_stdout);
}

/// `arc_fit` is out of every pipeline: it checked vertices only, so the four sides of a square became
/// one full-circle `G3 X0 Y0 I10 J10`, and `--mode safe` accepted it.
#[test]
fn rewrite_gcode_and_optimize_never_turn_a_square_into_an_arc() {
    let input = temp_path("square_no_arc.gcode");
    std::fs::write(
        &input,
        concat!(
            "M83\n",
            "G1 X0 Y0 Z0.2 F1000\n",
            "G1 X20 Y0 E1\n",
            "G1 X20 Y20 E1\n",
            "G1 X0 Y20 E1\n",
            "G1 X0 Y0 E1\n",
        ),
    )
    .unwrap();
    for flags in [
        &["--mode", "safe"][..],
        &["--mode", "balanced"],
        &["--mode", "max"],
        &["--optimize"],
        &["--optimize", "--reorder-travel"],
    ] {
        let out = Command::new(bin())
            .args(["rewrite-gcode", input.to_str().unwrap()])
            .args(flags)
            .output()
            .unwrap();
        assert!(out.status.success(), "{flags:?}");
        let gcode = String::from_utf8(out.stdout).unwrap();
        assert!(
            !gcode
                .lines()
                .any(|l| l.starts_with("G2 ") || l.starts_with("G3 ")),
            "{flags:?} emitted an arc:\n{gcode}"
        );
        assert!(
            gcode.contains("X20") && gcode.contains("Y20"),
            "{flags:?} lost the square:\n{gcode}"
        );
    }
    std::fs::remove_file(&input).unwrap();

    let optimized = temp_path("square_no_arc.json");
    let out = Command::new(bin())
        .args([
            "optimize",
            fixture("gcode", "square").to_str().unwrap(),
            "-o",
            optimized.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let ir: Toolpath = serde_json::from_str(&std::fs::read_to_string(&optimized).unwrap()).unwrap();
    assert!(ir.segments.iter().all(|s| s.kind != SegmentKind::Arc));
    std::fs::remove_file(&optimized).unwrap();
}

/// ABB RAPID output is disabled. Every CLI route to it exits non-zero with nothing on stdout and
/// nothing at (or beside) the paths it was asked to write.
#[test]
fn every_route_to_robot_rapid_refuses_and_writes_nothing() {
    let ir = fixture("gcode", "square");
    let ir = ir.to_str().unwrap();
    let profile = temp_path("rapid_profile.json");
    std::fs::write(
        &profile,
        r#"{"version": 1, "firmware": {"flavor": "rapid"}}"#,
    )
    .unwrap();
    let profile = profile.to_str().unwrap();
    let gcode = temp_path("rapid_rewrite.gcode");
    std::fs::write(&gcode, "G1 X0 Y0 Z0.2 F1000\nG1 X10 Y0 E1\n").unwrap();
    let gcode = gcode.to_str().unwrap();
    let step_nc = temp_path("rapid_refused.stpnc");
    let step_nc = step_nc.to_str().unwrap();
    let program = temp_path("rapid_refused.mod");
    std::fs::write(&program, "previous program\n").unwrap();
    let program = program.to_str().unwrap();

    for args in [
        &["emit", ir, "--format", "robot-rapid"][..],
        &["emit", ir, "--format", "rapid"],
        &["emit", ir, "--flavor", "robot-rapid"],
        &["emit", ir, "--profile", profile],
        &["emit", ir, "--format", "robot-rapid", "-o", program],
        &["emit", ir, "--format", "robot-rapid", "--step-nc", step_nc],
        &[
            "emit",
            ir,
            "--format",
            "robot-rapid",
            "--step-nc",
            step_nc,
            "-o",
            program,
        ],
        &["rewrite-gcode", gcode, "--profile", profile, "-o", program],
        &[
            "rewrite-gcode",
            gcode,
            "--profile",
            profile,
            "--mode",
            "safe",
        ],
    ] {
        let out = Command::new(bin()).args(args).output().unwrap();
        assert!(!out.status.success(), "{args:?} must fail");
        assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("ABB RAPID output is disabled") && stderr.contains("robot-krl"),
            "{args:?}: {stderr}"
        );
        assert_eq!(
            std::fs::read_to_string(program).unwrap(),
            "previous program\n",
            "{args:?} touched the destination"
        );
        assert!(!std::path::Path::new(step_nc).exists(), "{args:?}");
        for path in [program, step_nc] {
            assert!(
                !std::path::Path::new(&format!("{path}.dry-partial")).exists(),
                "{args:?} left a partial file"
            );
        }
    }
    for path in [profile, gcode, program] {
        std::fs::remove_file(path).unwrap();
    }
}
