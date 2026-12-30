//! What a source-preserving rewrite may touch, and the spans it writes.
//!
//! The rewrite fails closed. A line is rewritten only if every word on it is a modelled motion word, in
//! a modelled state (known units, `G94`, `G17` for an arc, no canned cycle), from a position the file
//! itself establishes. **Every other line is copied**, and makes unknown whatever it could change. So
//! two things have to hold where the two meet:
//!
//! * **The rewriter only relies on what the file establishes.** A copied line may home the machine, move
//!   its origin, change tools or run a macro. After it a position is unknown until the source states it
//!   again, whatever the importer last lifted.
//! * **A copied line runs in the state it was written for.** The spans are written in millimetres and
//!   absolute coordinates, so units, distance mode, extruder mode, extruder coordinate, flow, feedrate
//!   and motion command go back to the source's own after each span.

use super::lift::{
    ExtruderCoordinate, GcodeImportError, GcodeMotionSpan, ImportedGcode, E_WORD_RESOLUTION_MM,
};
use super::{
    word_value, DistanceMode, ExtrusionMode, GcodeModalState, GcodeRecord, MotionMode,
    ParsedGcodeLine, ProcessCommand, StateCommand, UnitMode,
};
use crate::emit::{emit_span, format_number, EmitParams, FirmwareFlavor, ModalState};
use crate::ir::{Segment, SegmentKind, Toolpath};
use crate::units::{Feedrate, Length};

/// Ten times a `G` code, so that `G91.1` is distinct from `G91`; `-1` for anything finer.
pub(super) fn tenths(code: f64) -> i32 {
    let scaled = code * 10.0;
    if (scaled - scaled.round()).abs() <= 1e-6 {
        scaled.round() as i32
    } else {
        -1
    }
}

/// Whether `G` code `tenths` replaces `G0`-`G3` as the active motion command: splines, threading,
/// probing and canned cycles, and `G80`, after which none is active.
pub(super) fn replaces_motion(tenths: i32) -> bool {
    matches!(tenths, 50..=53 | 330 | 331 | 380..=389 | 730 | 760 | 800 | 810..=890)
}

/// `G` codes that only set a mode, on any controller that knows them, and leave the axis words of their
/// line to the active motion command.
fn is_modal_setting(tenths: i32) -> bool {
    matches!(
        tenths,
        170 | 180
            | 190
            | 200
            | 210
            | 400
            | 610
            | 611
            | 640
            | 900
            | 901
            | 910
            | 911
            | 930
            | 940
            | 950
    )
}

/// Which modes are known to be the ones this parser assumes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Assumed {
    /// `G20`/`G21`, not `G70`/`G71`.
    units: bool,
    /// `G90`/`G91` as last stated in the file.
    distance: bool,
    /// `M82`/`M83` as last stated in the file.
    extrusion: bool,
    /// The active motion command, which a line of bare axis words continues.
    motion: bool,
    /// `G17`.
    plane: bool,
    /// `G94`: `F` is a distance per minute.
    feed: bool,
    /// `G91.1`: `I`/`J` are relative to the arc's start.
    centres: bool,
    /// Axis words are plain coordinates. Cleared for good by a `G` code that is not on the list in
    /// [`Assumed::apply`]: it may be polar coordinates, diameter programming or a modal macro.
    coordinates: bool,
    /// No cutter compensation. LinuxCNC refuses the `G21` of a span while it is on.
    path: bool,
}

impl Assumed {
    /// The defaults of a program that states nothing.
    const DEFAULT: Assumed = Assumed {
        units: true,
        distance: true,
        extrusion: true,
        motion: true,
        plane: true,
        feed: true,
        centres: true,
        coordinates: true,
        path: true,
    };

    fn apply(&mut self, line: &ParsedGcodeLine, comments: bool) {
        self.apply_words(line);
        if let Some(text) = &hidden_text(line, comments) {
            // The modes may have been changed, and to what depends on who reads the line.
            *self = Assumed {
                units: false,
                distance: false,
                extrusion: false,
                motion: false,
                plane: false,
                feed: false,
                centres: false,
                path: false,
                coordinates: self.coordinates,
            };
            // Nothing states plain coordinates again, so these are given up only for a reason.
            match hidden_line(text) {
                Some(hidden) => {
                    let mut stated = Assumed::DEFAULT;
                    stated.apply_words(&hidden);
                    self.coordinates &= stated.coordinates;
                }
                None => self.coordinates &= !names_a_command(text),
            }
        }
    }

    fn apply_words(&mut self, line: &ParsedGcodeLine) {
        for word in line.words.iter().filter(|word| word.letter == 'M') {
            self.extrusion |= matches!(tenths(word.value), 820 | 830);
        }
        for word in line.words.iter().filter(|word| word.letter == 'G') {
            match tenths(word.value) {
                200 | 210 => self.units = true,
                700 | 710 => self.units = false,
                170 => self.plane = true,
                171..=199 => self.plane = false,
                940 => self.feed = true,
                930 | 950 => self.feed = false,
                911 => self.centres = true,
                901 => self.centres = false,
                900 | 910 => self.distance = true,
                0 | 10 | 20 | 30 => self.motion = true,
                400 => self.path = true,
                410 | 411 | 420 | 421 => self.path = false,
                code if replaces_motion(code) || is_modal_setting(code) => {}
                // Motion, homing, offsets, tool length, spindle modes, and the levelling and
                // calibration commands of printer firmware.
                40
                | 100
                | 110
                | 280..=309
                | 320
                | 340
                | 390..=399
                | 430
                | 431
                | 490
                | 520..=593
                | 920..=923
                | 960
                | 970
                | 980
                | 990
                | 1500..=1509
                | 3800
                | 3920
                | 4250 => {}
                _ => self.coordinates = false,
            }
        }
    }
}

/// How a program leaves the order of its lines. Import reads it top to bottom, so what it knows about
/// the machine ends wherever control arrives from, or returns from, somewhere else.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ControlFlow {
    /// `( … )` is a comment. It is on a mill. Printer firmware may take it for words, so it is not in a
    /// program that uses an extruder or a heater.
    comments: bool,
    /// Some line jumps or calls, so any `N` or `O` label may be a target.
    jumps: bool,
    /// The program may start again from its own end.
    loops: bool,
    /// The modes at such a place. Units, distance mode, extruder mode, motion command and plane are
    /// unknown until the file states them. The rarer ones are unknown if the file changes them anywhere.
    entered: Assumed,
}

impl ControlFlow {
    fn scan(lines: &[ParsedGcodeLine]) -> Self {
        let comments = !lines.iter().any(|line| {
            line.words.iter().any(|word| word.letter == 'E') || has_m_code(line, &PRINTER_M_CODES)
        });
        let mut flow = ControlFlow {
            comments,
            jumps: false,
            loops: false,
            entered: Assumed::DEFAULT,
        };
        let mut starts = true;
        for line in lines.iter().filter(|line| !line.words.is_empty()) {
            // A program number at the top labels the whole file.
            flow.jumps |= transfers_control(line) || (is_program_label(line) && !starts);
            flow.loops |= has_m_code(line, &[470, 990]);
            if let Some(hidden) = hidden_text(line, comments).and_then(|text| hidden_line(&text)) {
                flow.jumps |= transfers_control(&hidden);
                flow.loops |= has_m_code(&hidden, &[470, 990]);
            }
            starts = false;

            let mut stated = Assumed::DEFAULT;
            stated.apply(line, comments);
            flow.entered.feed &= stated.feed;
            flow.entered.centres &= stated.centres;
            flow.entered.coordinates &= stated.coordinates;
            flow.entered.path &= stated.path;
        }
        flow.entered.units = false;
        flow.entered.distance = false;
        flow.entered.extrusion = false;
        flow.entered.motion = false;
        flow.entered.plane = false;
        flow
    }

    fn is_target(&self, line: &ParsedGcodeLine) -> bool {
        // Read from the text: a line that scans only in part keeps no `N` word.
        self.jumps && (is_program_label(line) || line.raw.trim_start().starts_with(['N', 'n']))
    }
}

/// The part of a line that the parser did not read as words, if a machine may act on it: `M38 G91` names
/// a file on a printer and changes the distance mode on a mill, and `G28 X G91` scans only in part.
///
/// With `comments`, what stands in parentheses is left out. Without, the line is read both ways.
fn hidden_text(line: &ParsedGcodeLine, comments: bool) -> Option<String> {
    let [command] = line.words[..] else {
        return None;
    };
    // Only these two are messages on every machine that has them.
    if command.letter == 'M' && matches!(tenths(command.value), 1170 | 1180) {
        return None;
    }
    let after_word = |text: &str| -> usize {
        let number = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+');
        text.char_indices()
            .skip(1)
            .find(|(_, c)| !number(*c))
            .map_or(text.len(), |(at, _)| at)
    };
    let mut text = line.raw.trim_start();
    if text.starts_with(['N', 'n']) {
        text = text[after_word(text)..].trim_start();
    }
    let text = &text[after_word(text)..];
    let hides = |text: &String| {
        text.contains(|c: char| c.is_ascii_alphabetic())
            && (super::takes_free_text(&command) || names_a_command(text))
    };
    let as_words = || text.split([';', '*']).next().map(str::to_owned);
    Some(without_comments(text))
        .filter(hides)
        .or_else(|| as_words().filter(|text| !comments && hides(text)))
}

/// `text` up to a `;` or a checksum, without its `( … )` comments. A comment that does not end, or has
/// another `(` in it, is an error on one controller and something else on the next: from there on
/// everything is kept.
fn without_comments(mut text: &str) -> String {
    let mut out = String::new();
    while let Some(at) = text.find(['(', ';', '*']) {
        out.push_str(&text[..at]);
        if !text[at..].starts_with('(') {
            return out;
        }
        match text[at + 1..].split_once(')') {
            Some((comment, rest)) if !comment.contains('(') => {
                out.push(' ');
                text = rest;
            }
            _ => {
                text = &text[at..];
                break;
            }
        }
    }
    out + text
}

/// `text` as the words it would be on a machine that reads it so.
fn hidden_line(text: &str) -> Option<ParsedGcodeLine> {
    super::parse_line(0, text, &mut GcodeModalState::default())
        .ok()
        .filter(|line| !is_degraded(line))
}

/// Whether `text` has a `G` or `M` word in it. The `g39_3rd_layer` of a Bambu macro is not one.
fn names_a_command(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars.iter().enumerate().any(|(at, c)| {
        let starts = at == 0 || !(chars[at - 1].is_ascii_alphanumeric() || chars[at - 1] == '_');
        let digits = chars[at + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        matches!(c, 'G' | 'g' | 'M' | 'm')
            && starts
            && digits > 0
            && chars.get(at + 1 + digits) != Some(&'_')
    })
}

/// Whether the part of the line that the parser did not read has an `E` with a number behind it. A printer may
/// run a move there, also behind a quoted text (`M118 S"hi" G1 X33 E2`); only the text of `M117` has no end.
fn has_unread_extrusion(line: &ParsedGcodeLine) -> bool {
    let mut quoted = false;
    let end = line.raw.find(|c| {
        quoted ^= c == '"';
        c == ';' && !quoted
    });
    let number = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+');
    is_degraded(line)
        && !has_m_code(line, &[1170])
        && line.raw[..end.unwrap_or(line.raw.len())]
            .split(['E', 'e'])
            .skip(1)
            .any(|rest| rest.trim_start().starts_with(number))
}

fn has_m_code(line: &ParsedGcodeLine, codes: &[i32]) -> bool {
    line.words
        .iter()
        .any(|word| word.letter == 'M' && codes.contains(&tenths(word.value)))
}

fn first_word(line: &ParsedGcodeLine) -> Option<&super::GcodeWord> {
    line.words.iter().find(|word| word.letter != 'N')
}

fn is_program_label(line: &ParsedGcodeLine) -> bool {
    first_word(line).is_some_and(|word| word.letter == 'O')
}

/// Whether other lines may run between this one and the next: `M96`-`M99`, `M198`, `M47`, a Siemens
/// `L100`, and the lathe cycles that name a block of lines (`G71 P10 Q20`).
fn transfers_control(line: &ParsedGcodeLine) -> bool {
    has_m_code(line, &[470, 960, 970, 980, 990, 1980])
        || first_word(line).is_some_and(|word| word.letter == 'L' && word.value != 0.0)
        || (word(line, 'P').is_some()
            && word(line, 'Q').is_some()
            && line.words.iter().any(|word| {
                word.letter == 'G' && matches!(tenths(word.value), 700 | 710 | 720 | 730)
            }))
}

/// Which of the importer's running values the source has actually established.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Known {
    pos: [bool; 3],
    e: bool,
    flow: bool,
    feed: bool,
}

impl Known {
    const NOTHING: Known = Known {
        pos: [false; 3],
        e: false,
        flow: false,
        feed: false,
    };
}

/// The source program's own state between two lines.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SourceState {
    modes: GcodeModalState,
    assumed: Assumed,
    known: Known,
    /// The extruder mode was stated after the distance mode, so no firmware lets the latter decide it.
    e_mode_is_later: bool,
    /// A `G90` or `G91` that every firmware runs stands before.
    distance_is_stated: bool,
    /// Extruder coordinate (mm) and feedrate (mm/min) as lifted.
    e: ExtruderCoordinate,
    feedrate: Option<f64>,
    flow: f64,
}

/// What one source line is to the rewrite.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct LineTraits {
    /// Nothing but modelled motion, from an established state. Copied all the same where
    /// [`ImportedGcode::rewritable_lines`] finds the flow factor in the way.
    plain: bool,
    /// Any axis may be elsewhere after the line.
    moves: bool,
    resets_feed: bool,
    states_e: bool,
    /// Some firmware may count an `E` of the line from the extruder coordinate.
    reads_e: bool,
    sets_e: bool,
    /// Moves the extruder coordinate on some firmware and leaves it on other.
    splits_e: bool,
    states_motion: bool,
    /// Has axis words for whichever motion command is active.
    continues_motion: bool,
}

/// What an imported program is for, as far as the program and the machine profile say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramKind {
    /// It uses an extruder or a heater, and nothing speaks for a mill.
    Printer,
    /// Nothing speaks for a printer, and this is a mill's, a router's or a laser's.
    Cnc(String),
    /// Neither, or both; this is why.
    Unclear(String),
}

/// The first command of `line` that no printer program without extrusion has.
///
/// `G17`, `G53`-`G59`, `G80` and `M30` are left out: Marlin, RepRapFirmware or Prusa firmware have them
/// too. So are canned cycles without `Z` and `R`, because `G76` and `G80`-`G89` calibrate a Prusa.
fn cnc_command(line: &ParsedGcodeLine) -> Option<super::GcodeWord> {
    let cycle = word(line, 'Z').is_some() && word(line, 'R').is_some();
    line.words
        .iter()
        .find(|word| match word.letter {
            'M' => {
                matches!(
                    tenths(word.value),
                    30 | 40 | 50 | 60 | 70 | 80 | 90 | 130 | 140
                )
            }
            'G' => match tenths(word.value) {
                400 | 410 | 411 | 430 | 431 | 490 | 640 | 930..=970 => true,
                730 | 760 | 810..=890 => cycle,
                _ => false,
            },
            _ => false,
        })
        .copied()
}

/// Line and command of the first [`cnc_command`] of a program, those behind a comment included.
fn cnc_evidence(lines: &[ParsedGcodeLine]) -> Option<(usize, String)> {
    lines.iter().find_map(|line| {
        let hidden = || {
            let named = !line.words.iter().any(super::takes_free_text);
            let text = named.then(|| hidden_text(line, true)).flatten()?;
            cnc_command(&hidden_line(&text)?)
        };
        let word = cnc_command(line).or_else(hidden)?;
        Some((
            line.source_line,
            format!("{}{}", word.letter, format_number(word.value)),
        ))
    })
}

/// Whether the program uses an extruder or a heater.
///
/// `E` is a thread's lead or taper on `G32`, `G33` and `G76`, and on the lines that continue them. `M82`,
/// `M83`, `M104` and `M109` are other things on a Haas (a tool clamp, an air jet, a probe arm, operator
/// input), so in a program that starts a spindle only `E` counts.
fn printer_evidence(lines: &[ParsedGcodeLine]) -> bool {
    uses_an_extruder_or_heater(lines, |_| true)
}

/// The same, where only the `E` of lines for which `counts` holds is an extruder's.
fn uses_an_extruder_or_heater(
    lines: &[ParsedGcodeLine],
    counts: fn(&ParsedGcodeLine) -> bool,
) -> bool {
    let mut threading = false;
    let extrudes = lines.iter().any(|line| {
        for word in line.words.iter().filter(|word| word.letter == 'G') {
            match tenths(word.value) {
                320 | 330 | 331 | 760 => threading = true,
                code if replaces_motion(code) || matches!(code, 0 | 10 | 20 | 30 | 280 | 920) => {
                    threading = false
                }
                _ => {}
            }
        }
        !threading && word(line, 'E').is_some() && counts(line)
    });
    let spindle = lines
        .iter()
        .any(|line| has_m_code(line, &[30, 40, 130, 140]));
    let heats = || lines.iter().any(|line| has_m_code(line, &PRINTER_M_CODES));
    extrudes || (!spindle && heats())
}

/// Extruder mode and heaters.
const PRINTER_M_CODES: [i32; 6] = [820, 830, 1040, 1090, 1400, 1900];

/// Per-line context recorded by the import; one more state than there are lines.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SourceContext {
    cnc: Option<(usize, String)>,
    prints: bool,
    a_printers: bool,
    /// Some move has an `E`, so the mode of `E` matters.
    moves_e: bool,
    flow: ControlFlow,
    states: Vec<SourceState>,
    lines: Vec<LineTraits>,
}

/// Which running values every firmware agrees on after a line with several commands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Agreed {
    pub units: bool,
    pub distance: bool,
    pub extrusion: bool,
    pub motion: bool,
    pub pos: bool,
    pub e: bool,
    pub feed: bool,
    pub flow: bool,
}

/// What a line that is not plain motion may change.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Effect {
    position: bool,
    e: bool,
    /// Some printer firmware does not have the command, or uses it otherwise. A macro of that name may run
    /// there and change `E`.
    e_on_some: bool,
    /// Everything else too: feedrate and flow.
    rest: bool,
}

impl Effect {
    const EVERYTHING: Effect = Effect {
        position: true,
        e: true,
        e_on_some: true,
        rest: true,
    };

    /// On the firmware that has the command.
    fn is_none(self) -> bool {
        !(self.position || self.e || self.rest)
    }
}

fn word(line: &ParsedGcodeLine, letter: char) -> Option<f64> {
    word_value(&line.words, letter)
}

fn states_any(line: &ParsedGcodeLine, letters: &[char]) -> bool {
    line.words.iter().any(|word| letters.contains(&word.letter))
}

/// The line has no word outside `letters` and none twice.
fn only_words(line: &ParsedGcodeLine, letters: &[char]) -> bool {
    line.words.iter().enumerate().all(|(index, word)| {
        letters.contains(&word.letter)
            && !line.words[..index]
                .iter()
                .any(|earlier| earlier.letter == word.letter)
    })
}

/// The line is an `M` command that takes axis letters, `F` or `T` as parameters or as text. With a move on the
/// line they may be the move's: RepRapFirmware runs both commands of `M106 S5 G1 X33 E2`.
fn owns_its_parameters(line: &ParsedGcodeLine) -> bool {
    !commands_a_move(line)
        && first_word(line).is_some_and(|first| {
            first.letter == 'M'
                && matches!(
                    tenths(first.value),
                    730 | 1040
                        | 1050
                        | 1060
                        | 1070
                        | 1090
                        | 1100
                        | 1150
                        | 1170
                        | 1180
                        | 2010
                        | 2030
                        | 2040
                        | 2050
                        | 2210
                        | 5720
                        | 5930
                        | 9000
                )
        })
}

/// The parser kept the command and gave up on the rest of the line.
pub(super) fn is_degraded(line: &ParsedGcodeLine) -> bool {
    let code = line.raw.split([';', '*']).next().unwrap_or("");
    code.chars().filter(char::is_ascii_alphabetic).count() > line.words.len()
}

/// The line has a `G0`-`G3`, first or behind another command.
fn commands_a_move(line: &ParsedGcodeLine) -> bool {
    (line.words.iter())
        .any(|word| word.letter == 'G' && matches!(tenths(word.value), 0 | 10 | 20 | 30))
}

/// `G92` with nothing but the coordinates it sets.
fn is_plain_g92(line: &ParsedGcodeLine) -> bool {
    line.record == GcodeRecord::State(StateCommand::SetPosition)
        && only_words(line, &['N', 'G', 'X', 'Y', 'Z', 'E'])
        && states_any(line, &['X', 'Y', 'Z', 'E'])
}

/// The effect of any line that is neither plain motion nor a plain `G92`.
///
/// The list of harmless commands is closed. A command that is not on it may do anything.
fn effect_of(line: &ParsedGcodeLine) -> Effect {
    let owned = owns_its_parameters(line);
    let mut effect = Effect::default();
    // Homing names its axes without numbers (`G28 X`), and has parameters of its own.
    if first_word(line).is_some_and(|first| first.letter == 'G' && tenths(first.value) == 280) {
        effect.position = true;
        return effect;
    }
    if is_degraded(line) && !owned {
        return Effect::EVERYTHING;
    }
    for word in &line.words {
        let code = tenths(word.value);
        match word.letter {
            'G' => match code {
                // `G1 H1` is a move of a homing file on RepRapFirmware.
                0 | 10 | 20 | 30 => effect.e_on_some |= states_any(line, &['H']),
                40 | 170..=210 | 900 | 910 => {}
                _ if is_modal_setting(code) => effect.e_on_some = true,
                280 => effect.position = true,
                // The machine frame, offsets, the end of a cycle.
                300 | 430 | 431 | 490 | 520 | 530 | 540..=593 | 800 => {
                    effect.position = true;
                    effect.e_on_some = true;
                }
                // Without words it may zero every axis, the extruder included.
                920 => {
                    effect.position = true;
                    effect.e = true;
                }
                _ => return Effect::EVERYTHING,
            },
            'M' => match code {
                30
                | 40
                | 50
                | 70
                | 80
                | 90
                | 730
                | 820
                | 830
                | 1040..=1070
                | 1090
                | 1100
                | 1150
                | 1170
                | 1180
                | 1400
                | 1410
                | 1900
                | 1910
                | 2010
                | 2030
                | 2040
                | 2050
                | 2200
                | 4000
                | 5720
                | 5930
                | 9000 => {}
                // With a `T` it is the factor of that tool, which need not be the active one.
                2210 if states_any(line, &['S']) && !states_any(line, &['T']) => {}
                _ => return Effect::EVERYTHING,
            },
            'T' if !owned => return Effect::EVERYTHING,
            _ => {}
        }
    }
    if !owned {
        // Whether these words move anything depends on the controller (`G90 X10` does on a mill and
        // does not on a printer).
        effect.position |= line.words.iter().any(|word| {
            !matches!(
                word.letter,
                'N' | 'G' | 'M' | 'T' | 'E' | 'F' | 'S' | 'P' | 'H' | 'D' | 'O'
            )
        });
        effect.e |= states_any(line, &['E']);
    }
    effect
}

/// The feedrate word of a line that commands nothing else (`F1200`, `G90 F1200`).
///
/// It is modal for the moves that follow. An `F` on an `M` line or an unmodelled command is that
/// command's own parameter.
pub(super) fn standalone_feedrate(line: &ParsedGcodeLine) -> Option<f64> {
    if matches!(line.record, GcodeRecord::Motion(_))
        || !effect_of(line).is_none()
        || states_any(line, &['M'])
    {
        return None;
    }
    word(line, 'F')
}

/// The first word of `line` that import drops although the machine acts on it, if any.
///
/// Commands the importer does not model at all have a record of their own and are not repeated here.
pub(super) fn dropped_word(line: &ParsedGcodeLine) -> Option<super::GcodeWord> {
    let motion = match &line.record {
        GcodeRecord::Motion(motion) => motion,
        GcodeRecord::Other { .. } => return None,
        GcodeRecord::Process(ProcessCommand::Tool(_)) if beside_tool_change(line).is_some() => {
            return beside_tool_change(line);
        }
        _ if is_plain_g92(line) || owns_its_parameters(line) => return None,
        _ => {
            let axis = |word: &&super::GcodeWord| matches!(word.letter, 'X' | 'Y' | 'Z');
            return line.words.iter().find(axis).copied();
        }
    };
    // The import-only KRL dialect spells its commands with letters of its own.
    if states_any(
        line,
        &[
            super::ROBOT_PT,
            super::ROBOT_LIN,
            super::ROBOT_CIRC,
            super::ROBOT_WAIT,
        ],
    ) {
        return None;
    }
    line.words
        .iter()
        .find(|word| match word.letter {
            'G' => !matches!(
                tenths(word.value),
                0 | 10 | 20 | 30 | 40 | 170 | 200 | 210 | 400 | 610 | 640 | 900 | 910 | 911 | 940
            ),
            // Whether it holds for the `E` of its own line depends on the machine.
            'M' => !matches!(tenths(word.value), 820 | 830) || motion.e.is_some(),
            'S' | 'P' => motion.mode != MotionMode::Dwell,
            'N' | 'X' | 'Y' | 'Z' | 'E' | 'F' | 'I' | 'J' | 'A' | 'B' | 'C' => false,
            _ => true,
        })
        .copied()
}

/// What a reader has to check on a line that import reads as a tool change.
///
/// In `T1 M104 S200` it is the heater, fan or flow command, which import leaves out. In `G28 T3` it is the
/// `T`, which a printer may take for a parameter. Nothing on the tool change of a mill.
fn beside_tool_change(line: &ParsedGcodeLine) -> Option<super::GcodeWord> {
    if super::is_mill_tool_change(&line.words) {
        return None;
    }
    let modeled = |word: &&super::GcodeWord| {
        word.letter == 'M' && matches!(tenths(word.value), 1040 | 1060 | 1070 | 1090 | 2210)
    };
    let selects = first_word(line).is_some_and(|word| word.letter == 'T');
    line.words.iter().find(modeled).copied().or_else(|| {
        line.words
            .iter()
            .rfind(|word| word.letter == 'T' && !selects)
            .copied()
    })
}

impl SourceContext {
    pub(super) fn new(
        modes: GcodeModalState,
        e_is_stated: bool,
        lines: &[ParsedGcodeLine],
    ) -> Self {
        let flow = ControlFlow::scan(lines);
        let cnc = cnc_evidence(lines);
        let extrudes = |line: &ParsedGcodeLine| matches!(line.record, GcodeRecord::Motion(_));
        let moves_e = (lines.iter()).any(|line| extrudes(line) && word(line, 'E').is_some());
        SourceContext {
            a_printers: cnc.is_none() && uses_an_extruder_or_heater(lines, extrudes),
            cnc,
            prints: printer_evidence(lines),
            moves_e,
            flow,
            states: vec![SourceState {
                modes,
                assumed: if flow.loops {
                    flow.entered
                } else {
                    Assumed {
                        // An `M83` of the job before may be in force, so until the file states the mode its
                        // moves with `E` are copied, which is right in both.
                        extrusion: e_is_stated || !moves_e,
                        ..Assumed::DEFAULT
                    }
                },
                // A job starts with the extruder at 0 and the flow at 100 %. Where the axes are, and
                // how fast they last moved, is up to whatever ran before.
                known: Known {
                    e: !flow.loops,
                    flow: !flow.loops,
                    ..Known::NOTHING
                },
                e_mode_is_later: false,
                distance_is_stated: false,
                e: ExtruderCoordinate::default(),
                feedrate: None,
                flow: 1.0,
            }],
            lines: Vec::new(),
        }
    }

    /// Whether `line` is an arc that the importer's in-plane, incremental-centre geometry would misread.
    /// Call before [`SourceContext::push`].
    pub(super) fn is_foreign_arc(&self, line: &ParsedGcodeLine) -> bool {
        self.is_foreign_arc_of(line, line)
    }

    /// The same for `command`, one of several on `line`.
    pub(super) fn is_foreign_arc_of(
        &self,
        command: &ParsedGcodeLine,
        line: &ParsedGcodeLine,
    ) -> bool {
        let mut assumed = self.states[self.states.len() - 1].assumed;
        assumed.apply(line, self.flow.comments);
        matches!(&command.record, GcodeRecord::Motion(motion) if is_arc(motion.mode))
            && !(assumed.plane && assumed.centres)
    }

    /// The modes in force after the lines recorded so far.
    pub(super) fn modes(&self) -> GcodeModalState {
        self.states[self.states.len() - 1].modes
    }

    /// Whether the program is a printer's beyond doubt, so that several commands on a line are a question. A
    /// mill obeys them all, and its programs may have an `E` too (`G187 P2 E0.025` on a Haas), so here only
    /// the `E` of a move speaks for a printer.
    pub(super) fn is_a_printers(&self) -> bool {
        self.a_printers
    }

    /// Whether writing or losing a mode of `E` could change what the program does.
    fn e_mode_matters(&self) -> bool {
        self.a_printers || self.moves_e
    }

    /// Record one line, with the importer's running values after it. `agreed` is given for a line with
    /// several commands.
    pub(super) fn push(
        &mut self,
        line: &ParsedGcodeLine,
        e: ExtruderCoordinate,
        feedrate: Option<f64>,
        flow: f64,
        agreed: Option<Agreed>,
    ) {
        let mut before = self.states[self.states.len() - 1];
        let target = self.flow.is_target(line);
        if target {
            before.assumed = self.flow.entered;
            before.known = Known::NOTHING;
        }
        let mut assumed = before.assumed;
        assumed.apply(line, self.flow.comments);
        let mut known = before.known;
        let relative = line.state_after.distance_mode == DistanceMode::Relative;
        let absolute_e = line.state_after.extrusion_mode == ExtrusionMode::Absolute;
        let axis_words = ['X', 'Y', 'Z'].map(|letter| word(line, letter).is_some());
        let owned = owns_its_parameters(line);
        let g_codes = || {
            line.words
                .iter()
                .filter(|word| word.letter == 'G')
                .map(|word| tenths(word.value))
        };
        let states_e = !owned && word(line, 'E').is_some();
        let states_feed = !owned && (word(line, 'F').is_some() || word(line, 'V').is_some());
        let states_motion = commands_a_move(line);
        // A firmware that runs one command of a line, or all of them in order, may read `E` in the mode
        // before the line, after it, or in between.
        let unread_e = has_unread_extrusion(line);
        let maybe_absolute_e = absolute_e
            || before.modes.extrusion_mode == ExtrusionMode::Absolute
            || !(before.assumed.extrusion && assumed.extrusion)
            || has_m_code(line, &[820]);
        let mut traits = LineTraits {
            states_e: states_e && matches!(line.record, GcodeRecord::Motion(_)),
            // On any firmware. Where they differ the line is never rewritten.
            reads_e: (states_e || unread_e) && maybe_absolute_e && !is_plain_g92(line),
            splits_e: states_e && !absolute_e,
            states_motion,
            continues_motion: !owned
                && !states_motion
                && states_any(line, &['X', 'Y', 'Z', 'E', 'I', 'J', 'K'])
                // Dwells, cycles, homing, offsets and origins have axis words of their own.
                && !g_codes().any(|code| {
                    replaces_motion(code)
                        || matches!(code, 40 | 100 | 280 | 300 | 520 | 920..=923)
                }),
            ..LineTraits::default()
        };

        let plain = match &line.record {
            GcodeRecord::Motion(motion) => {
                let arc = is_arc(motion.mode);
                let words: &[char] = if arc {
                    &['N', 'G', 'X', 'Y', 'Z', 'E', 'F', 'I', 'J']
                } else {
                    &['N', 'G', 'X', 'Y', 'Z', 'E', 'F']
                };
                let modelled = assumed.units
                    && assumed.feed
                    && assumed.coordinates
                    && assumed.distance
                    && assumed.motion
                    && assumed.path
                    && (assumed.extrusion || !states_e)
                    // The label has to stay.
                    && !target
                    && (!arc || (assumed.plane && assumed.centres));
                (modelled
                    && only_words(line, words)
                    && g_codes().all(|code| matches!(code, 0 | 10 | 20 | 30)))
                .then_some(arc)
            }
            _ => None,
        };
        if let Some(arc) = plain {
            let states_axis =
                |is_known: bool| (0..3).any(|axis| axis_words[axis] && known.pos[axis] == is_known);
            // A bead whose start is known in part would be split at a point that is not on its path.
            let from_unknown = states_axis(false) && (relative || (states_e && states_axis(true)));
            // An arc needs its start in the plane, and its start height if it climbs.
            let arc_from_unknown =
                arc && !(known.pos[0] && known.pos[1] && (known.pos[2] || !axis_words[2]));
            // `G91` makes `E` relative as well on some firmware, and not on others.
            // And an `E` that firmwares count from different coordinates has to stay as it is.
            let unclear_e =
                states_e && absolute_e && (relative || !known.e || !before.e.is_agreed());
            // The emitter writes an extruding `G0` as `G1`, and `safe` merges it with plain travels.
            let extruding_rapid = states_e && line.state_after.motion == Some(MotionMode::Rapid);
            // On Marlin the `G90` and `G91` around a span would set a mode of `E` that is unknown. Only
            // after a `G90` of the source can a span do without.
            let hides_e_mode = !assumed.extrusion
                && self.e_mode_matters()
                && (relative || !before.distance_is_stated);
            traits.plain =
                !(from_unknown || arc_from_unknown || unclear_e || extruding_rapid || hides_e_mode);
            traits.moves = true;
            traits.resets_feed = states_feed;
            if !(relative || hides_e_mode) {
                for (known, stated) in known.pos.iter_mut().zip(axis_words) {
                    *known |= stated;
                }
            }
            if states_e && absolute_e {
                known.e = !relative;
            }
            known.feed |= states_feed;
        } else if is_plain_g92(line) {
            // The axes it leaves out may still be measured from somewhere else than assumed.
            let readable = assumed.units && assumed.coordinates;
            for (known, stated) in known.pos.iter_mut().zip(axis_words) {
                *known = if stated { readable } else { *known };
            }
            known.e = if states_e { readable } else { known.e };
            traits.moves = axis_words.contains(&true);
            traits.sets_e = states_e;
        } else {
            let effect = effect_of(line);
            if effect.position {
                known.pos = [false; 3];
            }
            traits.moves = effect.position;
            // In a program without `E` nothing depends on it.
            known.e &= !(effect.e || effect.e_on_some && !self.flow.comments);
            assumed.motion &= !effect.rest;
            if states_feed || effect.rest || g_codes().any(|code| (930..=950).contains(&code)) {
                let lifted = matches!(line.record, GcodeRecord::Motion(_))
                    || standalone_feedrate(line).is_some();
                known.feed = states_feed && lifted && !effect.rest && assumed.feed && assumed.units;
                traits.resets_feed = true;
            }
            if effect.rest {
                known.flow = false;
            } else if matches!(line.record, GcodeRecord::Process(ProcessCommand::Flow(_))) {
                known.flow = true;
            }
        }

        if transfers_control(line) {
            assumed = self.flow.entered;
            known = Known::NOTHING;
        }
        if unread_e || hidden_text(line, self.flow.comments).is_some() {
            known = Known::NOTHING;
            traits.moves = true;
            traits.resets_feed = true;
        }
        if let Some(agreed) = agreed {
            // Such a line can take knowledge away, but adds none: Marlin does not run the `G91` of
            // `M104 S200 G91`, and a second such line changes nothing about that. It cannot jump either, so
            // in a program that does, every command runs.
            let stated = |mode: bool| mode || self.flow.jumps;
            assumed.units &= agreed.units && stated(before.assumed.units);
            assumed.distance &= agreed.distance && stated(before.assumed.distance);
            assumed.extrusion &= agreed.extrusion && stated(before.assumed.extrusion);
            assumed.motion &= agreed.motion && stated(before.assumed.motion);
            known.pos = known.pos.map(|known| known && agreed.pos);
            known.e &= agreed.e;
            known.feed &= agreed.feed && before.known.feed;
            known.flow &= agreed.flow && before.known.flow;
            traits.moves |= !agreed.pos;
            traits.resets_feed |= !agreed.feed;
        }
        // Wherever control goes, bare axis words there continue the motion command.
        traits.continues_motion |= transfers_control(line);
        if target || transfers_control(line) {
            traits.moves = true;
            traits.resets_feed = true;
        }

        let mut e_mode_is_later = before.e_mode_is_later;
        let mut distance_is_stated = before.distance_is_stated;
        for word in &line.words {
            match (word.letter, tenths(word.value)) {
                ('G', 900 | 910) => {
                    e_mode_is_later = false;
                    distance_is_stated |= agreed.is_none();
                }
                ('M', 820 | 830) => e_mode_is_later = true,
                _ => {}
            }
        }
        self.lines.push(traits);
        self.states.push(SourceState {
            modes: line.state_after,
            assumed,
            known,
            e_mode_is_later,
            distance_is_stated,
            e,
            feedrate,
            flow,
        });
    }

    /// For the state before each line, whether a later line reads the extruder coordinate before one
    /// states it anew. The lines for which `rewritten` holds do not count: a span with absolute `E` states
    /// the coordinate itself, and after it this question is asked again.
    fn extruder_is_read(&self, rewritten: impl Fn(usize) -> bool) -> Vec<bool> {
        if self.flow.jumps {
            // Any line may be the next one.
            return vec![self.lines.iter().any(|line| line.reads_e); self.states.len()];
        }
        let mut read = vec![false; self.states.len()];
        for (index, line) in self.lines.iter().enumerate().rev() {
            read[index] = if line.reads_e {
                !rewritten(index)
            } else {
                read[index + 1] && !line.sets_e
            };
        }
        read
    }

    /// Whether the active motion command after `state` matters to the next copied line that moves.
    fn motion_is_continued(&self, state: usize, rewritable: &[bool]) -> bool {
        (state..self.lines.len())
            .find(|index| {
                let line = self.lines[*index];
                rewritable[*index] || line.states_motion || line.continues_motion
            })
            .is_some_and(|index| !rewritable[index] && self.lines[index].continues_motion)
    }
}

fn is_arc(mode: MotionMode) -> bool {
    matches!(
        mode,
        MotionMode::ClockwiseArc | MotionMode::CounterClockwiseArc
    )
}

/// A run of consecutive lines that a rewrite may replace, and the toolpath to start from.
#[derive(Debug, Clone, PartialEq)]
pub struct GcodeRewriteSpan {
    pub span: GcodeMotionSpan,
    /// The span as the source itself establishes it. A coordinate that is unknown when the span
    /// starts is `None` until a move states it, and a feedrate is `0` until one is stated.
    pub toolpath: Toolpath,
}

impl ImportedGcode {
    /// Whether this is a printer's program or a mill's. `flavor` is what the machine profile states, and
    /// `None` if there is no profile or it states none.
    pub fn program_kind(&self, flavor: Option<FirmwareFlavor>) -> ProgramKind {
        let printer = if self.context.prints {
            Some("it uses an extruder or a heater")
        } else if flavor.is_some_and(|flavor| flavor.has_extruder()) {
            Some("the machine profile is a printer's")
        } else {
            None
        };
        let mill = match &self.context.cnc {
            Some((line, command)) => Some(format!("line {line} has {command}")),
            None if flavor.is_some_and(|flavor| !flavor.has_extruder()) => {
                Some("the machine profile is for a machine without an extruder".into())
            }
            None => None,
        };
        match (printer, mill) {
            (Some(_), None) if self.context.prints => ProgramKind::Printer,
            // Mills run printer firmware too, so the profile only keeps the program from being refused.
            (Some(profile), None) => {
                ProgramKind::Unclear(format!("{profile}, but nothing extrudes or heats"))
            }
            (None, Some(mill)) => ProgramKind::Cnc(format!("{mill}, and nothing extrudes")),
            (Some(printer), Some(mill)) => ProgramKind::Unclear(format!("{printer}, but {mill}")),
            (None, None) => ProgramKind::Unclear(
                "it has no extrusion and no heater command, but no spindle, coolant or other CNC \
                 command either"
                    .into(),
            ),
        }
    }

    /// Whether the passes that raise moves without extrusion ([`OptimizeMode::Max`] and
    /// [`optimize_aggressive_pipeline`]) may run on this program: `Err` for a CNC program, whose cuts
    /// are such moves (#382), and a warning for the user if the program does not say what it is.
    ///
    /// [`OptimizeMode::Max`]: crate::OptimizeMode::Max
    /// [`optimize_aggressive_pipeline`]: crate::optimize_aggressive_pipeline
    pub fn check_travel_lift(
        &self,
        flavor: Option<FirmwareFlavor>,
    ) -> Result<Option<String>, String> {
        match self.program_kind(flavor) {
            ProgramKind::Printer => Ok(None),
            ProgramKind::Cnc(why) => Err(format!(
                "this is a CNC program ({why}), and `max` and `--optimize --reorder-travel` raise its \
                 cuts by 0.4 mm, because they take every move without extrusion for a travel (issue \
                 #382). Use `--mode safe` (`--rewrite safe` for `upload`)"
            )),
            // Rapids cut nothing, and arcs are not raised.
            ProgramKind::Unclear(_)
                if !self.toolpath.segments.iter().any(Segment::is_feed_travel) =>
            {
                Ok(None)
            }
            ProgramKind::Unclear(why) => Ok(Some(format!(
                "cannot tell whether this is a printer or a CNC program: {why}. Moves without \
                 extrusion are raised by 0.4 mm; if any of them cuts, do not run the result and use \
                 `--mode safe` (`--rewrite safe` for `upload`)"
            ))),
        }
    }

    /// Per source line, whether a rewrite may replace it.
    fn rewritable_lines(&self) -> Vec<bool> {
        let scales_flow = self.scales_flow();
        let read = self.context.extruder_is_read(|_| false);
        let mut rewritable: Vec<bool> = self
            .context
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let state = &self.context.states[index];
                // Under a flow factor a span is written with the scaled amounts, which needs the
                // factor, and shifts the extruder coordinate, which needs a known one to restore.
                let unclear_flow = scales_flow && line.states_e && !state.known.flow;
                let unclear_shift =
                    line.states_e && !state.known.e && state.flow != 1.0 && read[index + 1];
                // The coordinate after a relative `E` depends on the firmware, so no `G92` restores it.
                let unclear_split = line.splits_e && read[index + 1];
                line.plain && !unclear_flow && !unclear_shift && !unclear_split
            })
            .collect();

        // A copied `X5 I1 J0 M8` continues the arc before it. A span that ended in that arc could not
        // hand over its motion command, because no word restores one without moving.
        let mut continued = false;
        for (index, line) in self.context.lines.iter().enumerate().rev() {
            let motion = self.context.states[index + 1].modes.motion;
            if continued && motion.is_some_and(is_arc) {
                rewritable[index] = false;
            }
            if rewritable[index] || line.states_motion {
                continued = false;
            } else if line.continues_motion {
                continued = true;
            }
        }
        rewritable
    }

    /// The spans a rewrite may replace, ready to be optimised and given to
    /// [`Self::emit_source_preserving_spans`]. Motion outside them is copied from the source.
    ///
    /// Use these rather than slices of [`Self::toolpath`]. The importer's running position ignores
    /// lines such as `G28`, so a slice can carry a start position that the machine is not at.
    pub fn rewrite_spans(&self) -> Vec<GcodeRewriteSpan> {
        let rewritable = self.rewritable_lines();
        let mut spans = Vec::new();
        for motion in self.motion_spans() {
            let mut offset = 0;
            while offset < motion.segment_count {
                let first = motion.first_source_line + offset;
                let run = rewritable[first - 1..motion.last_source_line]
                    .iter()
                    .take_while(|line| **line)
                    .count();
                if run == 0 {
                    offset += 1;
                    continue;
                }
                spans.push(self.rewrite_span(GcodeMotionSpan {
                    first_source_line: first,
                    last_source_line: first + run - 1,
                    first_segment: motion.first_segment + offset,
                    segment_count: run,
                }));
                offset += run;
            }
        }
        spans
    }

    fn rewrite_span(&self, span: GcodeMotionSpan) -> GcodeRewriteSpan {
        let mut segments = self.toolpath.segments[span.segment_range()].to_vec();
        for (segment, line) in segments.iter_mut().zip(span.first_source_line - 1..) {
            let states = &self.context.states;
            keep_established(segment, states[line].known, states[line + 1].known);
        }
        GcodeRewriteSpan {
            span,
            toolpath: self.with_segments(segments),
        }
    }

    fn with_segments(&self, segments: Vec<Segment>) -> Toolpath {
        Toolpath {
            version: self.toolpath.version,
            meta: self.toolpath.meta.clone(),
            segments,
        }
    }

    /// The whole toolpath with `spans`, one per [`Self::rewrite_spans`], in place of the lifted motion.
    pub fn with_rewritten_spans(&self, spans: &[Toolpath]) -> Toolpath {
        let mut segments = Vec::with_capacity(self.toolpath.segments.len());
        let mut next = 0;
        for (rewrite, given) in self.rewrite_spans().iter().zip(spans) {
            let range = rewrite.span.segment_range();
            segments.extend_from_slice(&self.toolpath.segments[next..range.start]);
            segments.extend_from_slice(&given.segments);
            next = range.end;
        }
        segments.extend_from_slice(&self.toolpath.segments[next..]);
        self.with_segments(segments)
    }

    /// Replace every rewritable motion line with the matching segment of `toolpath`.
    pub fn emit_source_preserving(
        &self,
        toolpath: &Toolpath,
        params: &EmitParams,
    ) -> Result<Vec<String>, GcodeImportError> {
        let spans = self.rewrite_spans();
        if toolpath.segments.len() < self.toolpath.segments.len() {
            return Err(GcodeImportError::new(
                0,
                "replacement toolpath has fewer segments than the imported source map",
            ));
        }
        let mut copied = vec![true; self.toolpath.segments.len()];
        for rewrite in &spans {
            copied[rewrite.span.segment_range()].fill(false);
        }
        for (index, _) in copied.iter().enumerate().filter(|(_, copied)| **copied) {
            if toolpath.segments[index] != self.toolpath.segments[index] {
                return Err(GcodeImportError::new(
                    self.segment_source_lines[index],
                    "this move can only be kept as written, not replaced: the line has other words, or \
                     starts from a state the file does not establish",
                ));
            }
        }
        let toolpaths: Vec<Toolpath> = spans
            .iter()
            .map(|rewrite| {
                self.with_segments(toolpath.segments[rewrite.span.segment_range()].to_vec())
            })
            .collect();
        self.emit_source_preserving_spans(&toolpaths, params)
    }

    fn scales_flow(&self) -> bool {
        self.toolpath
            .segments
            .iter()
            .any(|segment| segment.flow.is_some())
    }

    /// The replacement to write for `rewrite`, or a refusal when `given` cannot be one.
    fn replacement<'a>(
        &self,
        index: usize,
        rewrite: &'a GcodeRewriteSpan,
        given: &'a Toolpath,
    ) -> Result<&'a [Segment], GcodeImportError> {
        let lifted = &self.toolpath.segments[rewrite.span.segment_range()];
        if given.segments == lifted {
            return Ok(&rewrite.toolpath.segments);
        }
        // An altered span is only as good as the start it was computed from.
        if let (Some(first), Some(honest)) =
            (given.segments.first(), rewrite.toolpath.segments.first())
        {
            let assumed = (0..3).any(|axis| {
                first.start[axis].is_some()
                    && honest.start[axis].is_none()
                    && lifted[0].start[axis].is_some()
            });
            if assumed {
                return Err(GcodeImportError::new(
                    rewrite.span.first_source_line,
                    format!(
                        "motion span {index} was altered on the assumption of a start position the \
                         file does not establish; start from ImportedGcode::rewrite_spans"
                    ),
                ));
            }
        }
        // The copied lines after the span run from wherever it ends.
        let start = rewrite.toolpath.segments[0].start;
        let source = end_of(start, &rewrite.toolpath.segments);
        let written = end_of(start, &given.segments);
        let same = source.iter().zip(written).all(|pair| match pair {
            (Some(a), Some(b)) => (a.value() - b.value()).abs() <= END_TOLERANCE_MM,
            (a, b) => a.is_none() && b.is_none(),
        });
        if !same {
            return Err(GcodeImportError::new(
                rewrite.span.last_source_line,
                format!(
                    "the replacement for motion span {index} ends at another position than the source, \
                     and the lines after it depend on that position"
                ),
            ));
        }
        Ok(&given.segments)
    }

    /// Write `span_toolpaths`, one per [`Self::rewrite_spans`], between the copied source lines, so
    /// that each reads nothing from, and leaves nothing behind for, the lines around it.
    ///
    /// Only g-code flavors can be spliced: the others render a whole document per call. The
    /// spindle/laser power channel is refused for a related reason. The importer does not lift
    /// `S`/`M3`/`M5`, so the beam state the copied lines leave is unknown and a span cannot restore it.
    pub fn emit_source_preserving_spans(
        &self,
        span_toolpaths: &[Toolpath],
        params: &EmitParams,
    ) -> Result<Vec<String>, GcodeImportError> {
        refuse_document_flavors(params.flavor)?;
        if let Some((index, level)) = span_toolpaths
            .iter()
            .flat_map(|toolpath| toolpath.segments.iter())
            .enumerate()
            .find_map(|(index, segment)| segment.power.map(|level| (index, level)))
        {
            return Err(GcodeImportError::new(
                0,
                format!(
                    "a source-preserving rewrite cannot carry the spindle/laser power channel \
                     (segment {index} commands S{level}): g-code import does not lift `S`/`M3`/`M5`, \
                     so the beam state of the preserved source is unknown and a span prologue cannot \
                     restore it — emit the whole program instead of splicing it"
                ),
            ));
        }
        let rewrites = self.rewrite_spans();
        if rewrites.len() != span_toolpaths.len() {
            return Err(GcodeImportError::new(
                0,
                format!(
                    "cannot splice {} motion spans into {} rewritable ones",
                    span_toolpaths.len(),
                    rewrites.len()
                ),
            ));
        }
        let rewritable = self.rewritable_lines();
        let mut writer = SpanWriter {
            imported: self,
            // The RS-274 frame is emitted once per program, never per span, and a caller may hand us a
            // profile's `EmitParams` as they are.
            params: EmitParams {
                cnc_frame: None,
                ..params.clone()
            },
            scales_flow: self.scales_flow(),
            extruder_is_read: self.context.extruder_is_read(|index| rewritable[index]),
            rewritable,
            modal: ModalState::default(),
            e_error: ExtruderCoordinate::default(),
            out: Vec::with_capacity(self.source_lines.len()),
        };
        let mut next = 0;
        for (index, (rewrite, given)) in rewrites.iter().zip(span_toolpaths).enumerate() {
            writer.copy(next..rewrite.span.first_source_line - 1)?;
            writer.write(rewrite.span, self.replacement(index, rewrite, given)?)?;
            next = rewrite.span.last_source_line;
        }
        writer.copy(next..self.source_lines.len())?;
        Ok(writer.out)
    }
}

/// Emitted coordinates have six decimals; ends no further apart than the last one are the same.
const END_TOLERANCE_MM: f64 = 1e-6;

/// Where a machine at `start` is after `segments`, as far as they say.
fn end_of(start: [Option<Length>; 3], segments: &[Segment]) -> [Option<Length>; 3] {
    segments.last().map_or(start, |last| last.end)
}

/// Clear what `segment` claims beyond what the source has established around it.
fn keep_established(segment: &mut Segment, before: Known, after: Known) {
    let mut start_unknown = false;
    for axis in 0..3 {
        if !before.pos[axis] {
            start_unknown |= segment.start[axis].take().is_some();
        }
        if !after.pos[axis] {
            segment.end[axis] = None;
        }
    }
    if start_unknown && segment.kind == SegmentKind::Line {
        let squared: f64 = segment
            .start
            .iter()
            .zip(segment.end)
            .filter_map(|(start, end)| Some((end? - (*start)?).value()))
            .map(|delta| delta * delta)
            .sum();
        // The full length was finite, and this one is over fewer axes.
        segment.length = Length::mm(libm::sqrt(squared));
    }
    if !after.feed {
        segment.speed = Feedrate::ZERO;
    }
}

fn refuse_document_flavors(flavor: FirmwareFlavor) -> Result<(), GcodeImportError> {
    let description = match flavor {
        FirmwareFlavor::Rapid => {
            return Err(GcodeImportError::new(0, crate::emit::RAPID_DISABLED));
        }
        FirmwareFlavor::RobotKrl => "KRL: the KRL renderer emits a whole DEF/END module",
        FirmwareFlavor::Irbcam => "IRBCAM: the IRBCAM renderer emits a JSON targets document",
        FirmwareFlavor::IrbcamCsv => "IRBCAM CSV: the IRBCAM renderer emits a CSV targets document",
        FirmwareFlavor::Apt => "APT: the APT renderer emits a whole CLDATA file",
        FirmwareFlavor::Otp => "OpenToolpath: the renderer emits a package archive",
        _ => return Ok(()),
    };
    Err(GcodeImportError::new(
        0,
        format!(
            "source-preserving span rewrite is not defined for {description}, which cannot be spliced into a g-code file"
        ),
    ))
}

struct SpanWriter<'a> {
    imported: &'a ImportedGcode,
    params: EmitParams,
    scales_flow: bool,
    extruder_is_read: Vec<bool>,
    rewritable: Vec<bool>,
    modal: ModalState,
    /// Controller extruder coordinate minus the source's, on each kind of firmware.
    e_error: ExtruderCoordinate,
    out: Vec<String>,
}

impl SpanWriter<'_> {
    /// Copy source lines, and forget what they may have changed.
    fn copy(&mut self, lines: std::ops::Range<usize>) -> Result<(), GcodeImportError> {
        for index in lines {
            let line = self.imported.context.lines[index];
            if line.states_e && !self.params.flavor.has_extruder() {
                return Err(GcodeImportError::new(
                    index + 1,
                    format!(
                        "this extruding move can only be kept as written, and flavor {:?} has no \
                         extruder axis",
                        self.params.flavor
                    ),
                ));
            }
            if line.moves {
                (0..3).for_each(|axis| self.modal.forget_axis(axis));
            }
            if line.resets_feed {
                self.modal.forget_speed();
            }
            if line.sets_e {
                self.e_error = ExtruderCoordinate::default();
            }
            self.out.push(self.imported.source_lines[index].clone());
        }
        Ok(())
    }

    /// Write a span, and put the source's own state back after it.
    fn write(
        &mut self,
        span: GcodeMotionSpan,
        segments: &[Segment],
    ) -> Result<(), GcodeImportError> {
        let states = &self.imported.context.states;
        let before = states[span.first_source_line - 1];
        let after = states[span.last_source_line];
        if self.params.five_axis
            && segments
                .iter()
                .any(|segment| segment.end.iter().any(Option::is_none))
        {
            return Err(GcodeImportError::new(
                span.first_source_line,
                "a five-axis rewrite needs every linear axis, and the file does not establish them \
                 all here",
            ));
        }

        let extrudes = segments
            .iter()
            .any(|segment| segment.filament != Length::ZERO);
        if extrudes && !before.assumed.extrusion {
            return Err(GcodeImportError::new(
                span.first_source_line,
                "this span was altered to extrude, and the file does not establish an extruder mode \
                 to return to",
            ));
        }
        // An unknown extruder mode could not be put back, so such a span leaves it alone.
        let has_extruder = self.params.flavor.has_extruder() && before.assumed.extrusion;
        // Absolute `E` words need a coordinate. Where the file establishes none, setting one would
        // change what the copied lines after it mean.
        let params = EmitParams {
            relative_e: self.params.relative_e || !before.known.e,
            ..self.params.clone()
        };
        let sets_flow = has_extruder && self.scales_flow && before.known.flow;
        self.modal.e_abs = Length::mm(before.e.counting);
        let body = emit_span(segments, &params, &mut self.modal).map_err(|error| {
            GcodeImportError::new(0, format!("emit refused the rewrite: {error}"))
        })?;
        // A bead without filament has an `E` word too, and it counts from the coordinate.
        let states_e = !params.relative_e && body.iter().any(|line| line.contains(" E"));
        self.out.push("G21".to_string());
        // On Marlin `G90` sets the mode of `E` too. Where that is unknown the source has stated `G90` itself.
        if before.assumed.extrusion || !self.imported.context.e_mode_matters() {
            self.out.push("G90".to_string());
        }
        // `G21`/`G90` are universal; every other line here addresses a filament axis. CNC, laser and
        // robot controllers have none, and an unknown M-code aborts the program on LinuxCNC/Fanuc.
        if has_extruder {
            self.out.push(extruder_mode(params.relative_e));
            if states_e {
                self.out
                    .push(format!("G92 E{}", format_number(before.e.counting)));
                self.e_error = ExtruderCoordinate::default();
            }
            if sets_flow {
                self.out.push("M221 S100".to_string());
            }
        }

        let mut motion = None;
        for line in body {
            motion = match line.split(' ').next() {
                Some("G0") => Some(MotionMode::Rapid),
                Some("G1") => Some(MotionMode::Linear),
                Some("G2") => Some(MotionMode::ClockwiseArc),
                Some("G3") => Some(MotionMode::CounterClockwiseArc),
                _ => motion,
            };
            // A zero speed before the file states one leaves the controller's own standing.
            self.out.push(if before.known.feed {
                line
            } else {
                let words: Vec<&str> = line.split(' ').filter(|word| *word != "F0").collect();
                words.join(" ")
            });
        }
        if self.modal.speed == Some(Feedrate::ZERO) {
            self.modal.forget_speed();
        }

        if has_extruder {
            self.e_error = if !states_e {
                let written: f64 = segments
                    .iter()
                    .map(|segment| (segment.filament.value() * 1e6).round() / 1e6)
                    .sum();
                // A relative `E` that the span writes is no step on RepRapFirmware.
                ExtruderCoordinate {
                    counting: self.e_error.counting + written
                        - (after.e.counting - before.e.counting),
                    resting: self.e_error.resting - (after.e.resting - before.e.resting),
                }
            } else {
                ExtruderCoordinate::at(self.modal.e_abs.value() - after.e.counting)
            };
            let error = self.e_error.counting.abs().max(self.e_error.resting.abs());
            if self.extruder_is_read[span.last_source_line] && error > E_WORD_RESOLUTION_MM {
                if !after.known.e {
                    return Err(GcodeImportError::new(
                        span.first_source_line,
                        "this span was altered to extrude a different amount, and a later line \
                         depends on an extruder coordinate the file does not establish",
                    ));
                }
                self.out
                    .push(format!("G92 E{}", format_number(after.e.counting)));
                self.e_error = ExtruderCoordinate::default();
            }
        }
        if sets_flow && after.flow != 1.0 {
            self.out
                .push(format!("M221 S{}", format_number(after.flow * 100.0)));
        }
        let relative = after.modes.distance_mode == DistanceMode::Relative;
        let relative_e = after.modes.extrusion_mode == ExtrusionMode::Relative;
        let restores_e_mode = has_extruder && (relative || relative_e != params.relative_e);
        // In the source's order, because some firmware lets `G91` switch the extruder too.
        if restores_e_mode && !after.e_mode_is_later {
            self.out.push(extruder_mode(relative_e));
        }
        if relative {
            self.out.push("G91".to_string());
        }
        if restores_e_mode && after.e_mode_is_later {
            self.out.push(extruder_mode(relative_e));
        }
        let inches = after.modes.units == UnitMode::Inches;
        if inches {
            self.out.push("G20".to_string());
        }
        if let (Some(written), Some(source), true) =
            (self.modal.speed, after.feedrate, after.known.feed)
        {
            // Whether a controller converts its feedrate on `G20` is not something to rely on.
            if inches || written != Feedrate(source) {
                let feed = format_number(if inches { source / 25.4 } else { source });
                // Printers do not know an `F` without a command.
                let context = &self.imported.context;
                let prints = has_extruder
                    || self.params.flavor.has_extruder()
                        && (context.cnc.is_none() || context.moves_e);
                self.out.push(match (prints, after.modes.motion) {
                    (false, _) => format!("F{feed}"),
                    (true, Some(MotionMode::Rapid)) => {
                        motion = Some(MotionMode::Rapid);
                        format!("G0 F{feed}")
                    }
                    (true, _) => {
                        motion = Some(MotionMode::Linear);
                        format!("G1 F{feed}")
                    }
                });
                self.modal.forget_speed();
            }
        }
        // `X10 M8` on its own continues the source's motion command, not the last one written here.
        if motion != after.modes.motion
            && self
                .imported
                .context
                .motion_is_continued(span.last_source_line, &self.rewritable)
        {
            self.out.push(match after.modes.motion {
                Some(MotionMode::Rapid) => "G0".to_string(),
                Some(MotionMode::Linear) => "G1".to_string(),
                _ => return Err(GcodeImportError::new(
                    span.last_source_line,
                    "a line after this one continues its arc without a command of its own, which \
                         the rewritten program cannot restore",
                )),
            });
        }
        Ok(())
    }
}

fn extruder_mode(relative: bool) -> String {
    if relative { "M83" } else { "M82" }.to_string()
}
