//! Limits on a program whose filament depends on the firmware (F80), against an independent reading.
//!
//! [`as_relative`] counts `E` as one firmware does and writes the program with relative `E` only, which every
//! firmware reads alike. What verify says of that is what it must say of the original on that firmware.

use dry_core::{
    import_gcode_with_map, Contracts, FirmwareFlavor, GcodeImportParams, Report, Severity,
};
use std::collections::BTreeSet;

fn contracts() -> Contracts {
    Contracts {
        max_flow: Some(15.0),
        min_temp: Some(180.0),
        max_retraction_distance: Some(1.5),
        ..Contracts::default()
    }
}

fn as_relative(program: &[String], relative_e_counts: bool) -> String {
    let (mut relative, mut at) = (false, 0.0);
    let mut out = vec!["M83".to_string()];
    for line in program {
        let words: Vec<&str> = line.split(' ').collect();
        let e = words
            .iter()
            .find_map(|word| word.strip_prefix('E'))
            .map(|value| value.parse::<f64>().unwrap());
        out.push(match (words[0], e) {
            ("M82" | "M83", _) => {
                relative = words[0] == "M83";
                "; a mode".into()
            }
            ("G92", Some(value)) => {
                at = value;
                "; a coordinate".into()
            }
            (_, Some(value)) => {
                let moved = if relative { value } else { value - at };
                at = match (relative, relative_e_counts) {
                    (true, true) => at + value,
                    (true, false) => at,
                    (false, _) => value,
                };
                let others: Vec<_> = words.iter().filter(|word| !word.starts_with('E')).collect();
                format!(
                    "{} E{moved:.6}",
                    others
                        .iter()
                        .map(|word| **word)
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            }
            _ => line.clone(),
        });
    }
    out.join("\n") + "\n"
}

/// Rule and source line of every error of a limit. `shift` lines stand before the program.
fn errors(
    source: &str,
    flavor: Option<FirmwareFlavor>,
    shift: usize,
) -> (BTreeSet<(String, usize)>, Report) {
    let params = GcodeImportParams {
        line_width: Some(0.45),
        layer_height: Some(0.2),
        ..GcodeImportParams::default()
    };
    let mut imported = import_gcode_with_map(source, &params).unwrap();
    imported.read_as(flavor);
    let report = imported.verify(&contracts());
    let found = (report.findings.iter())
        .filter(|finding| finding.severity == Severity::Error)
        .map(|finding| {
            let line = imported.source_line_for_segment(finding.segment.unwrap());
            (finding.rule.clone(), line.unwrap() - shift)
        })
        .collect();
    (found, report)
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

fn program(random: &mut Random) -> Vec<String> {
    let mut lines = vec!["M104 S200".to_string(), "G1 X10 Y10 Z0.3 F1200".to_string()];
    let mut x = 10;
    for _ in 0..3 + random.below(9) {
        // Six decimals, so that no amount is 0 but for the rounding of a sum.
        let e = random.below(5_000_000) as f64 / 1e6 - 1.0;
        x += 1 + random.below(30);
        lines.push(match random.below(10) {
            0 | 1 => "M82".into(),
            2 | 3 => "M83".into(),
            4 => format!("G92 E{e:.6}"),
            5 => format!("M104 S{}", 100 * (1 + random.below(2))),
            6 => format!("G1 E{e:.6}"),
            _ => format!("G1 X{x} E{e:.6}"),
        });
    }
    // Withdrawn in steps while it is cold: the way to break another limit on each firmware.
    if random.below(4) == 0 {
        lines.extend(["M104 S100", "M83", "G92 E2"].map(String::from));
        lines.extend((0..random.below(4)).map(|_| "G1 E-1".to_string()));
        let e = random.below(3_000_000) as f64 / 1e6 - 1.0;
        lines.extend(["M82".to_string(), format!("G1 E{e:.6}")]);
    }
    lines
}

#[test]
fn each_firmware_gets_its_own_errors_and_no_firmware_an_excuse_for_none() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut differ, mut only_one, mut different_rules, mut none) = (0, 0, 0, 0);
    for _ in 0..10_000 {
        let lines = program(&mut random);
        let source = lines.join("\n") + "\n";
        let counting = errors(&as_relative(&lines, true), None, 1).0;
        let resting = errors(&as_relative(&lines, false), None, 1).0;
        for (flavor, expected) in [
            (FirmwareFlavor::Klipper, &counting),
            (FirmwareFlavor::Marlin, &counting),
            (FirmwareFlavor::Duet, &resting),
        ] {
            let (found, report) = errors(&source, Some(flavor), 0);
            assert_eq!(&found, expected, "{flavor:?}\n{source}");
            let guess = |f: &dry_core::Finding| f.message.contains("depends on the firmware");
            assert!(!report.findings.iter().any(guess), "{flavor:?}\n{source}");
        }
        let (found, report) = errors(&source, None, 0);
        let fails = !counting.is_empty() && !resting.is_empty();
        assert_eq!(!found.is_empty(), fails, "{source}\n{:#?}", report.findings);
        let shared: BTreeSet<_> = counting.intersection(&resting).cloned().collect();
        let either: BTreeSet<_> = counting.union(&resting).cloned().collect();
        let expected = if fails && shared.is_empty() {
            &either
        } else {
            &shared
        };
        assert_eq!(&found, expected, "{source}");
        // An error that only one firmware has is named.
        for (rule, _) in either.difference(&found) {
            let named = format!("{rule} was not checked");
            let named = |f: &dry_core::Finding| f.message.starts_with(&named);
            assert!(report.findings.iter().any(named), "{rule}\n{source}");
        }
        differ += usize::from(counting != resting);
        only_one += usize::from(counting.is_empty() != resting.is_empty());
        different_rules += usize::from(fails && shared.is_empty());
        none += usize::from(either.is_empty());
    }
    // The programs reach every case.
    for (what, count) in [
        ("differ", differ),
        ("only one", only_one),
        ("different", different_rules),
        ("none", none),
    ] {
        assert!(count > 100, "{what}: {count}");
    }
}

/// Each firmware breaks a limit, but not the same one, so nothing can run this program.
#[test]
fn errors_of_different_rules_on_each_firmware_stay_errors() {
    let source = "M104 S100\nM82\nG1 X10 Y10 Z0.3 F1200\nG0 X60\nG92 E2\nM83\nG1 E-1\nG1 E-1\nG1 E-1\nM82\nG1 E0.2\n";
    let limits = Contracts {
        max_flow: None,
        ..contracts()
    };
    // Both firmwares warn of a `G0` that pushes. That is no error that they agree on.
    let warned = source
        .replace("M104 S100", "M104 S200")
        .replace("G0 X60", "G0 X60 E1\nM104 S100");
    for (source, warnings) in [(source.to_string(), 0), (warned, 1)] {
        let imported = import_gcode_with_map(&source, &GcodeImportParams::default()).unwrap();
        let report = imported.verify(&limits);
        let (errors, others): (Vec<_>, Vec<_>) = (report.findings.iter())
            .map(|finding| {
                (
                    finding.severity,
                    finding.rule.as_str(),
                    finding.message.as_str(),
                )
            })
            .partition(|(severity, ..)| *severity == Severity::Error);
        assert_eq!(others.len(), warnings, "{others:?}");
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(errors[0].1, "cold-extrusion");
        assert!(errors[0].2.ends_with("(on Klipper and Marlin)"));
        assert_eq!(errors[1].1, "retraction-distance");
        assert!(errors[1].2.ends_with("(on RepRapFirmware)"));
    }
}
