//! Moves whose filament depends on the firmware.
//!
//! A relative `E` moves the `E` coordinate on Klipper and Marlin and leaves it on RepRapFirmware. So an
//! absolute `E` after a relative one, with no `G92 E` between, moves two different amounts.

use super::lift::ImportedGcode;
use crate::emit::FirmwareFlavor;
use crate::units::{Length, Volume};
use crate::verify::{verify, Contracts, Finding, Report, RuleId, Severity};
use std::collections::BTreeSet;

/// What a move pushes (or withdraws, negative) and deposits.
pub(super) type Amount = (Length, Volume);

/// The amounts of one move on each kind of firmware.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TwoAmounts {
    /// Klipper and Marlin.
    pub counting: Amount,
    /// RepRapFirmware.
    pub resting: Amount,
}

const REASON: &str =
    "a relative E before it moved the E coordinate on Klipper and Marlin, but not on \
                      RepRapFirmware, so this absolute E moves another amount there; state the \
                      coordinate with G92 E before it";

impl ImportedGcode {
    /// Take the program as `flavor` runs it: the filament of every move is that firmware's, and no longer
    /// reported as unclear. Without a flavor, or for one that no printer has, nothing changes: the toolpath
    /// has the amounts of Klipper and Marlin, and [`ImportedGcode::verify`] checks both.
    pub fn read_as(&mut self, flavor: Option<FirmwareFlavor>) {
        if flavor == Some(FirmwareFlavor::Marlin) {
            // There `G90` and `G91` set the mode of `E` as well.
            self.unstated_e = self.unstated_e.filter(|(_, axes_stated)| !axes_stated);
        }
        let amount: fn(&TwoAmounts) -> Amount = match flavor {
            Some(FirmwareFlavor::Klipper | FirmwareFlavor::Marlin) => |amounts| amounts.counting,
            Some(FirmwareFlavor::Duet) => |amounts| amounts.resting,
            _ => return,
        };
        self.set_amounts(amount);
        self.two_amounts.clear();
        let unclear = std::mem::take(&mut self.unclear_lines);
        self.unmodeled_commands
            .retain(|command| unclear.get(&command.source_line) != Some(&true));
    }

    fn set_amounts(&mut self, amount: fn(&TwoAmounts) -> Amount) {
        for (segment, amounts) in &self.two_amounts {
            let segment = &mut self.toolpath.segments[*segment];
            (segment.filament, segment.volume) = amount(amounts);
        }
    }

    /// [`verify`](crate::verify()) the toolpath, with the filament of each firmware where that is not known
    /// ([`ImportedGcode::read_as`]). See [`either`] for what the report then says.
    pub fn verify(&self, contracts: &Contracts) -> Report {
        let counting = verify(&self.toolpath, contracts);
        if self.two_amounts.is_empty() {
            return counting;
        }
        let mut other = self.clone();
        other.set_amounts(|amounts| amounts.resting);
        let resting = verify(&other.toolpath, contracts);
        either(
            ("Klipper and Marlin", counting),
            ("RepRapFirmware", resting),
        )
    }

    /// Why the import cannot tell what the move on this line pushes, if that is so.
    pub(crate) fn unclear_amount(&self, source_line: usize) -> Option<&'static str> {
        (self.unclear_lines.contains_key(&source_line)).then_some(REASON)
    }
}

/// One report for a program that two kinds of firmware read differently.
///
/// What both have stays. What only one has is no error while the other firmware runs the program within
/// all limits: the rule is `not-checked`, once, with the first such finding in the message. If each has some
/// error and none is the same, no firmware does, and the errors stay, with the name of the firmware.
fn either(one: (&str, Report), other: (&str, Report)) -> Report {
    let not_checked = RuleId::NotChecked.as_str();
    // Several checks that were not made on a move are told apart by the message.
    let key = |finding: &Finding| {
        let what = (finding.rule == not_checked).then(|| finding.message.clone());
        (finding.rule.clone(), finding.segment, what)
    };
    let keys = |report: &Report| -> BTreeSet<_> { report.findings.iter().map(key).collect() };
    let (in_one, in_other) = (keys(&one.1), keys(&other.1));
    let agreed_error = (one.1.findings.iter())
        .any(|finding| finding.severity == Severity::Error && in_other.contains(&key(finding)));
    let both_fail = !one.1.ok() && !other.1.ok() && !agreed_error;
    let mut findings = Vec::new();
    for ((name, report), against) in [(&one, &in_other), (&other, &in_one)] {
        let mut alone: Vec<(&Finding, usize)> = Vec::new();
        for finding in &report.findings {
            if against.contains(&key(finding)) {
                if std::ptr::eq(against, &in_other) {
                    findings.push(finding.clone());
                }
            } else if finding.rule == not_checked {
                findings.push(finding.clone());
            } else if both_fail && finding.severity == Severity::Error {
                findings.push(Finding {
                    message: format!("{} (on {name})", finding.message),
                    ..finding.clone()
                });
            } else if let Some((_, count)) = alone
                .iter_mut()
                .find(|(first, _)| first.rule == finding.rule)
            {
                *count += 1;
            } else {
                alone.push((finding, 1));
            }
        }
        findings.extend(alone.into_iter().map(|(first, count)| {
            let moves = match count {
                1 => "1 move".to_string(),
                n => format!("{n} moves, this is the first"),
            };
            Finding {
                rule: not_checked.to_string(),
                severity: RuleId::NotChecked.default_severity(),
                segment: first.segment,
                message: format!(
                    "{} was not checked on {moves}: the filament depends on the firmware, and on {name} only: {}",
                    first.rule, first.message
                ),
            }
        }));
    }
    Report { findings, ..one.1 }
}
