use super::rewrite::{dropped_word, standalone_feedrate, Agreed, SourceContext};
use super::two_amounts::{Amount, TwoAmounts};
use super::{
    hotend_index, parse_gcode_lines_with_state, rounded_code, sets_heater_or_fan, DistanceMode,
    ExtrusionMode, GcodeModalState, GcodeParseError, GcodeParser, GcodeRecord, GcodeWord,
    MotionMode, ParsedGcodeLine, ProcessCommand, SeveralCommands, StateCommand, UnitMode,
    FIRST_PSEUDO_TOOL,
};
use crate::emit::Kinematics;
use crate::ir::{Meta, Segment, SegmentKind, Toolpath};
use crate::units::{Angle, Area, Feedrate, Length, Volume};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
use std::io::Read;

/// Parameters for lifting parsed G-code motion into Dry L2.
///
/// G-code does not carry enough information to reconstruct line width/layer height reliably, so those
/// fields are optional. Filament diameter is enough to recover deposited volume from positive E motion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GcodeImportParams {
    pub version: u32,
    pub filament_diameter: f64,
    pub line_width: Option<f64>,
    pub layer_height: Option<f64>,
    pub relative_e: bool,
    /// The rotary kinematics the program was posted for, when it carries rotary words.
    ///
    /// `A`/`B`/`C` words do not say which model produced them — `A` plus `B` could be [`Kinematics::Ab`],
    /// `A` plus `C` could be [`Kinematics::Ac`] — so the model is an import *input*, sourced from a
    /// profile's `machine.five_axis` exactly as [`EmitParams::kinematics`] is. `None` is the 3-axis
    /// default: a program with no rotary words imports unchanged, and one that states them is refused
    /// rather than lifted with its orientation silently dropped (ADR 0002 §4).
    ///
    /// **The linear words are read as written.** Under a model whose `machine_position` is not the
    /// identity, `emit` writes X/Y/Z in machine coordinates, and the importer does not undo that
    /// transform: only the toolframe orientation round-trips, not the point it is applied at.
    pub kinematics: Option<Kinematics>,
}

impl Default for GcodeImportParams {
    fn default() -> Self {
        GcodeImportParams {
            version: 0,
            filament_diameter: 1.75,
            line_width: None,
            layer_height: None,
            relative_e: false,
            kinematics: None,
        }
    }
}

/// A located G-code import error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcodeImportError {
    pub source_line: usize,
    pub message: String,
}

impl GcodeImportError {
    pub(super) fn new(source_line: usize, message: impl Into<String>) -> Self {
        GcodeImportError {
            source_line,
            message: message.into(),
        }
    }
}

impl From<GcodeParseError> for GcodeImportError {
    fn from(value: GcodeParseError) -> Self {
        GcodeImportError {
            source_line: value.source_line,
            message: value.message,
        }
    }
}

impl std::fmt::Display for GcodeImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.source_line, self.message)
    }
}

impl std::error::Error for GcodeImportError {}

/// A lifted G-code program plus provenance from Dry segments back to source lines.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedGcode {
    pub toolpath: Toolpath,
    pub source_lines: Vec<String>,
    pub segment_source_lines: Vec<usize>,
    pub source_line_segments: Vec<Option<usize>>,
    /// Explicit G/M commands the importer preserves but does not model or verify.
    pub unmodeled_commands: Vec<UnmodeledGcode>,
    /// The segments whose filament depends on the firmware. `toolpath` has the amounts of Klipper and Marlin.
    pub(super) two_amounts: Vec<(usize, TwoAmounts)>,
    /// The source lines with such a move, and whether that is the only reason why they are reported.
    pub(super) unclear_lines: BTreeMap<usize, bool>,
    /// The first source line whose filament rests on a mode of `E` that no `M82` or `M83` stated, and whether
    /// a `G90` or `G91` stands before it.
    pub(super) unstated_e: Option<(usize, bool)>,
    /// What the source establishes about the machine around each line, for the rewrite.
    pub(super) context: SourceContext,
}

/// A source-located command that survives source-preserving output but is opaque to Dry's verifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmodeledGcode {
    pub source_line: usize,
    pub command: String,
    pub raw: String,
}

/// A contiguous source block containing only imported motion records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcodeMotionSpan {
    pub first_source_line: usize,
    pub last_source_line: usize,
    pub first_segment: usize,
    pub segment_count: usize,
}

impl GcodeMotionSpan {
    pub fn segment_range(self) -> std::ops::Range<usize> {
        self.first_segment..self.first_segment + self.segment_count
    }
}

impl ImportedGcode {
    /// The first source line that pushes what it does only because `E` is taken as absolute, though no `M82`
    /// or `M83` stands before it.
    ///
    /// `E` is absolute from power-on. An `M83` from elsewhere (`config.g`, a macro, the job before) stays in
    /// force, and the file cannot show it. A move that begins at `E` 0, as after `G92 E0`, is the same in both
    /// modes. After [`ImportedGcode::read_as`] for Marlin a `G90` or `G91` states the mode too. `None` if
    /// [`GcodeImportParams::relative_e`] is set.
    pub fn unstated_e_mode(&self) -> Option<usize> {
        self.unstated_e.map(|(line, _)| line)
    }

    pub fn source_line_for_segment(&self, segment: usize) -> Option<usize> {
        self.segment_source_lines.get(segment).copied()
    }

    pub fn segment_for_source_line(&self, source_line: usize) -> Option<usize> {
        source_line
            .checked_sub(1)
            .and_then(|idx| self.source_line_segments.get(idx))
            .copied()
            .flatten()
    }

    pub fn source_text(&self) -> String {
        self.source_lines.join("\n")
    }

    pub fn motion_spans(&self) -> Vec<GcodeMotionSpan> {
        let mut spans = Vec::new();
        let mut idx = 0;
        while idx < self.source_line_segments.len() {
            let Some(first_segment) = self.source_line_segments[idx] else {
                idx += 1;
                continue;
            };
            let first_source_line = idx + 1;
            let mut last_source_line = first_source_line;
            let mut segment_count = 1;
            idx += 1;
            while idx < self.source_line_segments.len() {
                let expected_segment = first_segment + segment_count;
                if self.source_line_segments[idx] != Some(expected_segment) {
                    break;
                }
                last_source_line = idx + 1;
                segment_count += 1;
                idx += 1;
            }
            spans.push(GcodeMotionSpan {
                first_source_line,
                last_source_line,
                first_segment,
                segment_count,
            });
        }
        spans
    }

    pub fn splice_motion_lines(
        &self,
        motion_lines: &[String],
    ) -> Result<Vec<String>, GcodeImportError> {
        if motion_lines.len() != self.segment_source_lines.len() {
            return Err(GcodeImportError::new(
                0,
                format!(
                    "cannot splice {} emitted motion lines into {} imported motion slots",
                    motion_lines.len(),
                    self.segment_source_lines.len()
                ),
            ));
        }

        if let Some(two) = (self.segment_source_lines.windows(2)).find(|pair| pair[0] == pair[1]) {
            return Err(GcodeImportError::new(
                two[0],
                "this line has several moves, and one motion line cannot replace it",
            ));
        }

        let mut lines = self.source_lines.clone();
        for (segment, line) in motion_lines.iter().enumerate() {
            let source_line = self.segment_source_lines[segment];
            let Some(slot) = source_line
                .checked_sub(1)
                .and_then(|idx| lines.get_mut(idx))
            else {
                return Err(GcodeImportError::new(
                    source_line,
                    "segment source line is outside the imported source",
                ));
            };
            *slot = line.clone();
        }
        Ok(lines)
    }

    pub fn splice_motion_spans(
        &self,
        span_motion_lines: &[Vec<String>],
    ) -> Result<Vec<String>, GcodeImportError> {
        let spans = self.motion_spans();
        if span_motion_lines.len() != spans.len() {
            return Err(GcodeImportError::new(
                0,
                format!(
                    "cannot splice {} emitted motion spans into {} imported motion spans",
                    span_motion_lines.len(),
                    spans.len()
                ),
            ));
        }

        let mut lines = Vec::new();
        let mut source_idx = 0;
        for (span, motion_lines) in spans.into_iter().zip(span_motion_lines) {
            let start = span.first_source_line - 1;
            let end = span.last_source_line;
            lines.extend(self.source_lines[source_idx..start].iter().cloned());
            lines.extend(motion_lines.iter().cloned());
            source_idx = end;
        }
        lines.extend(self.source_lines[source_idx..].iter().cloned());
        Ok(lines)
    }
}

/// The `E` coordinate in mm, as each kind of firmware counts it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct ExtruderCoordinate {
    /// Klipper and Marlin: a relative `E` moves it on.
    pub counting: f64,
    /// RepRapFirmware (`GCodes.cpp`, line 1877): a relative `E` leaves it.
    pub resting: f64,
}

impl ExtruderCoordinate {
    pub(super) fn at(value: f64) -> Self {
        ExtruderCoordinate {
            counting: value,
            resting: value,
        }
    }

    /// Whether every firmware has the same one.
    pub(super) fn is_agreed(self) -> bool {
        (self.counting - self.resting).abs() <= E_WORD_RESOLUTION_MM
    }
}

/// Coordinates no further apart than the last decimal of an emitted word are the same.
pub(super) const E_WORD_RESOLUTION_MM: f64 = 1e-6;

#[derive(Debug, Clone, PartialEq)]
struct LiftState {
    pos: [Option<f64>; 3],
    e: ExtruderCoordinate,
    feedrate: Option<f64>,
    /// The last temperature set without naming a tool, whichever tool was active.
    shared_temperature: Option<f64>,
    /// What each tool was itself set to, by name or while it was active. `None` is the active tool while it
    /// is not known which one that is.
    tool_temperatures: BTreeMap<Option<u32>, f64>,
    /// Firmware starts with tool 0 active. `tool` stays `None` until the file selects one. This is `None`
    /// only after a line that some machines read as a tool change.
    hotend: Option<u32>,
    /// Whether a heater command has named its tool. Until then the tools may be filaments that share one
    /// nozzle, and a tool change keeps the temperature. From then on a tool has only its own.
    names_hotends: bool,
    fan: Option<f64>,
    flow: f64,
    tool: Option<u32>,
    /// Last commanded `A`/`B`/`C` word in degrees, in that order. Rotary words are modal like the
    /// linear axes: `emit` writes one only when it changes, so a segment's orientation comes from the
    /// running state, not from the words on its own line.
    rotary: [Option<f64>; 3],
}

impl Default for LiftState {
    fn default() -> Self {
        LiftState {
            pos: [None, None, None],
            e: ExtruderCoordinate::default(),
            feedrate: None,
            shared_temperature: None,
            tool_temperatures: BTreeMap::new(),
            hotend: Some(0),
            names_hotends: false,
            fan: None,
            flow: 1.0,
            tool: None,
            rotary: [None, None, None],
        }
    }
}

impl LiftState {
    /// The temperature of the nozzle that prints, if the file states it.
    fn temperature(&self) -> Option<f64> {
        if self.names_hotends {
            self.tool_temperatures.get(&self.hotend).copied()
        } else {
            self.shared_temperature
        }
    }

    /// Unset what `other`, the same line as another machine reads it, has differently. Flow, `E`, feedrate
    /// and position have no unset state that the parts after import can handle. The larger flow counts,
    /// because the limits are upper ones, the others stay as they are here, and the line is reported.
    fn keep_agreed(&mut self, other: &LiftState) {
        let active = self
            .temperature()
            .filter(|_| self.temperature() == other.temperature());
        self.names_hotends |= other.names_hotends;
        self.flow = self.flow.max(other.flow);
        let unset = |value: &mut Option<f64>, other| *value = value.filter(|_| *value == other);
        unset(&mut self.shared_temperature, other.shared_temperature);
        unset(&mut self.fan, other.fan);
        self.tool = self.tool.filter(|_| self.tool == other.tool);
        self.tool_temperatures
            .retain(|tool, value| other.tool_temperatures.get(tool) == Some(value));
        if self.hotend != other.hotend {
            self.hotend = None;
            self.tool_temperatures.remove(&None);
            if let Some(active) = active {
                self.tool_temperatures.insert(None, active);
            }
        }
    }
}

/// Unset what `command` may have set to a value that cannot be read.
fn forget(command: &GcodeWord, state: &mut LiftState) {
    if !sets_heater_or_fan(command) {
        return;
    }
    if matches!(rounded_code(command.value), Some(106 | 107)) {
        state.fan = None;
    } else {
        state.shared_temperature = None;
        state.tool_temperatures.clear();
    }
}

fn initial_state(params: &GcodeImportParams) -> GcodeModalState {
    GcodeModalState {
        extrusion_mode: if params.relative_e {
            ExtrusionMode::Relative
        } else {
            ExtrusionMode::Absolute
        },
        ..GcodeModalState::default()
    }
}

/// Parse and lift a G-code string into a Dry L2 [`Toolpath`].
pub fn import_gcode(
    source: &str,
    params: &GcodeImportParams,
) -> Result<Toolpath, GcodeImportError> {
    Ok(import_gcode_with_map(source, params)?.toolpath)
}

/// Parse and lift a G-code string into Dry L2 with source-line mapping.
pub fn import_gcode_with_map(
    source: &str,
    params: &GcodeImportParams,
) -> Result<ImportedGcode, GcodeImportError> {
    import_parsed_gcode_with_map(
        parse_gcode_lines_with_state(source, initial_state(params))?,
        params,
    )
}

/// Parse and lift a G-code reader into a Dry L2 [`Toolpath`].
pub fn import_gcode_reader<R: Read>(
    reader: R,
    params: &GcodeImportParams,
) -> Result<Toolpath, GcodeImportError> {
    Ok(import_gcode_reader_with_map(reader, params)?.toolpath)
}

/// Parse and lift a G-code reader into Dry L2 with source-line mapping.
pub fn import_gcode_reader_with_map<R: Read>(
    reader: R,
    params: &GcodeImportParams,
) -> Result<ImportedGcode, GcodeImportError> {
    let lines = GcodeParser::from_reader(reader)
        .with_state(initial_state(params))
        .collect::<Result<Vec<_>, _>>()?;
    import_parsed_gcode_with_map(lines, params)
}

/// Lift already parsed G-code lines into a Dry L2 [`Toolpath`].
pub fn import_parsed_gcode<I>(
    lines: I,
    params: &GcodeImportParams,
) -> Result<Toolpath, GcodeImportError>
where
    I: IntoIterator<Item = ParsedGcodeLine>,
{
    Ok(import_parsed_gcode_with_map(lines, params)?.toolpath)
}

/// Lift already parsed G-code lines into Dry L2 with source-line mapping.
pub fn import_parsed_gcode_with_map<I>(
    lines: I,
    params: &GcodeImportParams,
) -> Result<ImportedGcode, GcodeImportError>
where
    I: IntoIterator<Item = ParsedGcodeLine>,
{
    validate_params(params)?;
    let shape = Shape {
        filament_area: filament_area(params.filament_diameter),
        width: params.line_width.map(Length::mm),
        height: params.layer_height.map(Length::mm),
        kinematics: params.kinematics,
    };
    let mut state = LiftState::default();
    let mut segments = Vec::new();
    let mut source_lines = Vec::new();
    let mut segment_source_lines = Vec::new();
    let mut source_line_segments = Vec::new();
    let mut unmodeled_commands = Vec::new();
    let mut two_amounts = Vec::new();
    let mut unclear_lines = BTreeMap::new();
    let mut unstated_e = None;
    let (mut e_stated, mut axes_stated) = (params.relative_e, false);
    let lines: Vec<ParsedGcodeLine> = lines.into_iter().collect();
    let mut context = SourceContext::new(initial_state(params), params.relative_e, &lines);

    for line in lines {
        source_lines.push(line.raw.clone());
        source_line_segments.push(None);
        let e_before = state.e.counting;
        let several =
            SeveralCommands::split(&line, context.modes()).filter(|_| context.is_a_printers());
        let (lifted, left_out, agreed) = match several {
            Some(several) => {
                let (lifted, left_out, agreed) =
                    run_several(&line, &several, &context, &shape, &mut state)?;
                (lifted, left_out, Some(agreed))
            }
            None => {
                let foreign_arc = context.is_foreign_arc(&line);
                let (segment, left_out) = run_command(&line, foreign_arc, &shape, &mut state)?;
                (segment.into_iter().collect(), left_out, None)
            }
        };
        if let (Some(slot), false) = (source_line_segments.last_mut(), lifted.is_empty()) {
            *slot = Some(segments.len());
        }
        if !e_stated {
            let states = |word: &GcodeWord, letter, codes: [i32; 2]| {
                word.letter == letter
                    && rounded_code(word.value).is_some_and(|code| codes.contains(&code))
            };
            let has_e = line.words.iter().any(|word| word.letter == 'E');
            let moves = !lifted.is_empty() || matches!(line.record, GcodeRecord::Motion(_));
            // Only what stands before the `E` counts for it.
            let mut words = line.words.iter();
            e_stated = (words.by_ref())
                .take_while(|word| word.letter != 'E')
                .any(|word| states(word, 'M', [82, 83]));
            axes_stated |= (line.words.iter()).any(|word| states(word, 'G', [90, 91]));
            if !e_stated && has_e && moves && e_before != 0.0 {
                unstated_e = Some((line.source_line, axes_stated));
            }
            e_stated |= unstated_e.is_some() || words.any(|word| states(word, 'M', [82, 83]));
        }
        segment_source_lines.extend(lifted.iter().map(|_| line.source_line));
        for Lifted { segment, amounts } in lifted {
            two_amounts.extend(amounts.map(|amounts| (segments.len(), amounts)));
            segments.push(segment);
        }
        if let Some(LeftOut { command, unclear }) = left_out {
            if let Some(alone) = unclear {
                unclear_lines.insert(command.source_line, alone);
            }
            unmodeled_commands.push(command);
        }
        context.push(&line, state.e, state.feedrate, state.flow, agreed);
    }

    Ok(ImportedGcode {
        toolpath: Toolpath {
            version: params.version,
            meta: Some(Meta {
                generator: Some("dry gcode importer".to_string()),
                units: Some("mm".to_string()),
                source_hash: None,
                invariants: vec!["imported-from-gcode".to_string()],
            }),
            segments,
        },
        source_lines,
        segment_source_lines,
        source_line_segments,
        unmodeled_commands,
        two_amounts,
        unclear_lines,
        unstated_e,
        context,
    })
}

/// What the import parameters say about every move.
struct Shape {
    filament_area: Area,
    width: Option<Length>,
    height: Option<Length>,
    kinematics: Option<Kinematics>,
}

/// The segment of a move, and the amounts of each firmware if they differ.
#[derive(Debug, Clone, PartialEq)]
struct Lifted {
    segment: Segment,
    amounts: Option<TwoAmounts>,
}

/// A command that the IR does not carry, or not in full.
struct LeftOut {
    command: UnmodeledGcode,
    /// The filament depends on the firmware; whether that is the only reason.
    unclear: Option<bool>,
}

/// Apply one command to `state`. Gives its segment, and the command itself if the IR does not carry it all.
fn run_command(
    line: &ParsedGcodeLine,
    foreign_arc: bool,
    shape: &Shape,
    state: &mut LiftState,
) -> Result<(Option<Lifted>, Option<LeftOut>), GcodeImportError> {
    let mut lifted = None;
    let mut left_out = None;
    let mut unclear = false;
    match &line.record {
        // An arc in another plane, or about an absolute centre, has no form in the IR. It is
        // reported below; the gap it leaves is a `continuity` error, which a wrong arc would hide.
        GcodeRecord::Motion(motion) if foreign_arc => {
            let factor = unit_factor(motion.state.units);
            if let Some(f) = motion.f {
                state.feedrate = Some(checked_feedrate(f, factor, motion.source_line)?);
            }
            let mode = motion.state.distance_mode;
            for (axis, value) in [motion.x, motion.y, motion.z].into_iter().enumerate() {
                state.pos[axis] = apply_axis(state.pos[axis], value, mode, factor);
            }
            unclear = extrusion(motion, state, factor).differ();
            let code = if motion.mode == MotionMode::ClockwiseArc {
                2.0
            } else {
                3.0
            };
            left_out = Some(unmodeled(line, 'G', code));
        }
        GcodeRecord::Motion(motion) => {
            lifted = lift_motion(motion, shape, state)?;
            unclear = matches!(
                lifted,
                Some(Lifted {
                    amounts: Some(_),
                    ..
                })
            );
            if lifted.is_none() {
                // A dwell whose time is not in `S` or `P` (`G4 X2`).
                left_out = Some(unmodeled(line, 'G', 4.0));
            }
        }
        GcodeRecord::State(StateCommand::SetPosition) => apply_g92(line, state)?,
        GcodeRecord::Process(command) => apply_process(*command, state),
        GcodeRecord::Other { letter, value } => {
            left_out = Some(unmodeled(line, *letter, *value));
        }
        _ => {}
    }
    if let Some(word) = dropped_word(line) {
        // An arc that was not lifted is named already.
        left_out = left_out.or_else(|| Some(unmodeled(line, word.letter, word.value)));
    }
    let unclear = unclear.then_some(left_out.is_none());
    if unclear.is_some() {
        left_out = left_out.or_else(|| {
            let code = line.words.iter().find(|word| word.letter == 'G');
            code.or_else(|| line.words.iter().find(|word| word.letter == 'E'))
                .map(|word| unmodeled(line, word.letter, word.value))
        });
    }
    if let Some(f) = standalone_feedrate(line) {
        let factor = unit_factor(line.state_after.units);
        state.feedrate = Some(checked_feedrate(f, factor, line.source_line)?);
    }
    Ok((lifted, left_out.map(|command| LeftOut { command, unclear })))
}

/// Apply a line with several commands to `state`, once for each way that machines read it.
///
/// If the line begins with a move, the move is the one with all the words of the line, as most machines make
/// it; otherwise every command runs. `E`, feedrate and position follow the move (or a leading `G92`), the
/// modes every command.
/// The temperature, tool and fan stay set only if all machines agree. The line is reported if they do not, or
/// if a command on it is left out.
fn run_several(
    line: &ParsedGcodeLine,
    several: &SeveralCommands,
    context: &SourceContext,
    shape: &Shape,
    state: &mut LiftState,
) -> Result<(Vec<Lifted>, Option<LeftOut>, Agreed), GcodeImportError> {
    let before = state.clone();
    let mut one = before.clone();
    let foreign_arc = context.is_foreign_arc_of(&several.first, line);
    let first = run_command(&several.first, foreign_arc, shape, &mut one);

    let mut segments = Vec::new();
    let mut left_out = None;
    let mut each_fails = false;
    let mut unclear = false;
    let mut alone = true;
    for command in &several.each {
        let foreign_arc = context.is_foreign_arc_of(command, line);
        match run_command(command, foreign_arc, shape, state) {
            Ok((segment, unmodeled)) => {
                segments.extend(segment);
                if let Some(unmodeled) = unmodeled {
                    unclear |= unmodeled.unclear.is_some();
                    alone &= unmodeled.unclear == Some(true);
                    left_out = left_out.or(Some(unmodeled.command));
                }
            }
            // The words of an arc may stand behind the next command (`G2 M106 S51 X20 I5`).
            Err(_) => each_fails = true,
        }
    }

    let (modes, every) = (several.first.state_after, line.state_after);
    let agreed = Agreed {
        units: modes.units == every.units,
        distance: modes.distance_mode == every.distance_mode,
        extrusion: modes.extrusion_mode == every.extrusion_mode,
        motion: modes.motion == every.motion,
        pos: one.pos == state.pos,
        e: one.e == state.e,
        feed: one.feedrate == state.feedrate,
        flow: one.flow == state.flow,
    };
    let modes_agree = agreed.units && agreed.distance && agreed.extrusion;
    let mut same = several.unreadable.is_empty() && modes_agree && one == *state;
    match (first, &several.first.record) {
        (Ok((segment, _)), GcodeRecord::Motion(motion)) if motion.mode != MotionMode::Dwell => {
            same &= segments.iter().eq(&segment);
            segments = keep_agreed_process(segment, &segments)
                .into_iter()
                .collect();
            (state.pos, state.e, state.feedrate) = (one.pos, one.e, one.feedrate);
        }
        _ if each_fails => {
            // The words of the whole line may still be a move (`G90 G2 X20 M106 S51 I5`).
            same = false;
            let mut whole = before;
            let foreign_arc = context.is_foreign_arc(line);
            let (segment, _) = run_command(line, foreign_arc, shape, &mut whole)?;
            segments = segment.into_iter().collect();
            (state.pos, state.e, state.feedrate) = (whole.pos, whole.e, whole.feedrate);
        }
        (Ok(_), GcodeRecord::State(StateCommand::SetPosition)) if segments.is_empty() => {
            (state.pos, state.e) = (one.pos, one.e);
        }
        (Ok((segment, _)), _) => same &= segments.iter().eq(&segment),
        // No machine runs the arc that the words of another command make (`G2 ... M205 X8`).
        (Err(_), _) => same = false,
    }
    state.keep_agreed(&one);
    if let Some(tool) = several.stray_tool.and_then(|word| hotend_index(word.value)) {
        let mut mill = state.clone();
        apply_process(ProcessCommand::Tool(tool), &mut mill);
        state.keep_agreed(&mill);
    }
    for command in &several.unreadable {
        forget(command, state);
    }

    alone &= same && several.stray_tool.is_none();
    let report = if same && several.stray_tool.is_none() {
        left_out.map(|command| command.command)
    } else {
        // Not every machine runs all of them, so a reader has to look up each.
        let name = |word: &GcodeWord| unmodeled(line, word.letter, word.value).command;
        let names: Vec<_> = several.commands.iter().map(name).collect();
        Some(names.join(" "))
    };
    let report = report.map(|command| LeftOut {
        command: UnmodeledGcode {
            source_line: line.source_line,
            command,
            raw: line.raw.clone(),
        },
        unclear: unclear.then_some(alone),
    });
    Ok((segments, report, agreed))
}

/// `segment` with the temperature and fan that all moves of `others` have too. No line changes the tool
/// between two moves.
fn keep_agreed_process(lifted: Option<Lifted>, others: &[Lifted]) -> Option<Lifted> {
    let mut lifted = lifted?;
    let segment = &mut lifted.segment;
    for Lifted { segment: other, .. } in others {
        segment.temperature = segment
            .temperature
            .filter(|_| segment.temperature == other.temperature);
        segment.fan = segment.fan.filter(|_| segment.fan == other.fan);
    }
    Some(lifted)
}

fn unmodeled(line: &ParsedGcodeLine, letter: char, value: f64) -> UnmodeledGcode {
    let value = if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    };
    UnmodeledGcode {
        source_line: line.source_line,
        command: format!("{letter}{value}"),
        raw: line.raw.clone(),
    }
}

fn validate_params(params: &GcodeImportParams) -> Result<(), GcodeImportError> {
    if !params.filament_diameter.is_finite() || params.filament_diameter <= 0.0 {
        return Err(GcodeImportError::new(
            0,
            "filament_diameter must be finite and positive",
        ));
    }
    // A finite diameter can still square to a non-finite cross-section, which would then multiply
    // every deposited length into a non-finite `volume`.
    if !filament_area(params.filament_diameter).value().is_finite() {
        return Err(GcodeImportError::new(
            0,
            "filament_diameter is too large to give a finite cross-section",
        ));
    }
    // The rotary inverse is infallible *given* finite offsets, exactly as `emit_stream` validates the
    // model once before the forward map. A NaN offset would otherwise reach the IR as a NaN
    // orientation, which is the ingress this validates against.
    if let Some(kinematics) = params.kinematics {
        kinematics
            .validate()
            .map_err(|error| GcodeImportError::new(0, format!("kinematics {error}")))?;
    }
    for (name, value) in [
        ("line_width", params.line_width),
        ("layer_height", params.layer_height),
    ] {
        if let Some(value) = value {
            if !value.is_finite() || value <= 0.0 {
                return Err(GcodeImportError::new(
                    0,
                    format!("{name} must be finite and positive when set"),
                ));
            }
        }
    }
    Ok(())
}

/// A feedrate word in mm/min.
fn checked_feedrate(f: f64, factor: f64, source_line: usize) -> Result<f64, GcodeImportError> {
    // A negative feedrate is not a slow move — it has no meaning on any machine, and it used to reach
    // `simulate` as a *negative* duration subtracted from the total. (Non-finite values were already
    // refused by the word scanner.)
    if f < 0.0 {
        return Err(GcodeImportError::new(
            source_line,
            format!("feedrate F{f} must not be negative"),
        ));
    }
    // Inches scale the word by 25.4, which overflows a finite `F` to `inf` (`G20` + `F1e307`).
    let scaled = f * factor;
    if !scaled.is_finite() {
        return Err(GcodeImportError::new(
            source_line,
            // `{f:e}` rather than `{f}`: an exponent-notation word round-trips to ~310 digits.
            format!("feedrate F{f:e} is not finite after unit conversion"),
        ));
    }
    Ok(scaled)
}

fn filament_area(diameter: f64) -> Area {
    let radius = diameter / 2.0;
    Area(PI * radius * radius)
}

fn unit_factor(units: UnitMode) -> f64 {
    match units {
        UnitMode::Millimeters => 1.0,
        UnitMode::Inches => 25.4,
    }
}

/// Apply this line's rotary words to the modal rotary state and read back the toolframe orientation.
///
/// The words alone do not identify the machine: `A`+`B` is [`Kinematics::Ab`], but `A`+`C` is
/// [`Kinematics::Ac`] and `B`+`C` is [`Kinematics::Bc`], and all three write the same letters a
/// tilting head does. So the model is supplied by the caller and everything else follows from it —
/// which two letters are axes, and how the pair inverts to a unit vector.
///
/// Three ways a program can fail to name an orientation, all refused rather than guessed
/// (ADR 0002 §4 — the alternative is a segment that confidently claims the wrong tool direction):
///
/// - rotary words with no model: nothing says whether `A20 C30` is `Ac` or a machine Dry cannot model;
/// - a rotary word the model has no axis for (`C` under `Ab`);
/// - only one of the model's two axes ever commanded — the other is at whatever the machine was left
///   at, which the program does not record. A partially known pose is not a direction vector, and
///   there is no "unknown" slot in `orientation` to put it in (unlike a linear axis, which the IR
///   carries as `None`).
///
/// A program with no rotary words at all is the 3-axis case: `None`, the identity toolframe.
fn lift_orientation(
    motion: &super::MotionRecord,
    kinematics: Option<Kinematics>,
    state: &mut LiftState,
) -> Result<Option<[f64; 3]>, GcodeImportError> {
    const LETTERS: [char; 3] = ['A', 'B', 'C'];
    let words = [motion.a, motion.b, motion.c];
    for (slot, value) in words.iter().enumerate() {
        if let Some(value) = value {
            state.rotary[slot] = Some(*value);
        }
    }
    if state.rotary.iter().all(Option::is_none) {
        return Ok(None);
    }
    let seen = || {
        LETTERS
            .iter()
            .zip(state.rotary)
            .filter(|(_, value)| value.is_some())
            .map(|(letter, _)| letter.to_string())
            .collect::<Vec<_>>()
            .join("/")
    };
    let Some(kinematics) = kinematics else {
        return Err(GcodeImportError::new(
            motion.source_line,
            format!(
                "rotary word {} carries a toolframe orientation, but no kinematic model was supplied \
                 to read it with: set GcodeImportParams::kinematics (a profile's machine.five_axis)",
                seen()
            ),
        ));
    };
    let axes = kinematics.rotary_letters();
    // A word the model has no axis for is diagnosed first: it says the *model* is wrong for this
    // program, which subsumes the missing-axis report the same line would otherwise produce.
    for (slot, letter) in LETTERS.iter().enumerate() {
        if let (false, Some(value)) = (axes.contains(letter), state.rotary[slot]) {
            return Err(GcodeImportError::new(
                motion.source_line,
                format!(
                    "rotary word {letter}{value} is not an axis of the {}{} kinematic model",
                    axes[0], axes[1]
                ),
            ));
        }
    }
    let mut values = [0.0; 2];
    for (index, letter) in axes.iter().enumerate() {
        let slot = LETTERS
            .iter()
            .position(|candidate| candidate == letter)
            .expect("a model's rotary axes are A, B or C");
        values[index] = state.rotary[slot].ok_or_else(|| {
            GcodeImportError::new(
                motion.source_line,
                format!(
                    "the program states rotary word {} but never {letter}, so the {}{} pose is \
                     only half known",
                    seen(),
                    axes[0],
                    axes[1]
                ),
            )
        })?;
    }
    Ok(Some(kinematics.orientation_from_rotary_words(values)))
}

fn lift_motion(
    motion: &super::MotionRecord,
    shape: &Shape,
    state: &mut LiftState,
) -> Result<Option<Lifted>, GcodeImportError> {
    let Shape {
        filament_area,
        width,
        height,
        kinematics,
    } = *shape;
    let factor = unit_factor(motion.state.units);
    if let Some(f) = motion.f {
        state.feedrate = Some(checked_feedrate(f, factor, motion.source_line)?);
    }
    // Zero means "not stated by this file": motion before the first `F` inherits the machine's
    // modal feedrate, which the program does not record. It stays accepted — the program is valid
    // on the machine — and such a move still contributes nothing to `simulate`'s metrics: that is
    // the branch `Dry.Semantics.SimulateMetrics.segmentMotionTime` models, and an attempt to change
    // it failed the `FM1.SIMULATE_METRICS` refinement corpus. See `engine::segment_motion_time` and
    // the pin in `crates/core/tests/ingress_validation.rs`.
    let speed = Feedrate(state.feedrate.unwrap_or(0.0));
    // Ahead of the dwell branch: a rotary word on any motion line updates the modal state, and a
    // dwell carries the machine's pose the same way it already carries speed/temperature/fan/tool.
    let orientation = lift_orientation(motion, kinematics, state)?;

    if motion.mode == MotionMode::Dwell {
        let dwell_s = motion.s.or_else(|| motion.p.map(|p| p / 1000.0));
        if dwell_s.is_none() {
            return Ok(None);
        }
        let pos = lengths(state.pos, motion.source_line)?;
        let segment = Segment {
            start: pos,
            end: pos,
            travel: true,
            speed,
            length: Length::ZERO,
            volume: Volume::ZERO,
            filament: Length::ZERO,
            width: None,
            height: None,
            kind: SegmentKind::Dwell,
            centre: None,
            clockwise: false,
            temperature: state.temperature(),
            fan: state.fan,
            flow: None,
            tool: state.tool,
            // The importer does not yet read `S`/`M3`/`M5` back into the power channel — the
            // emitter writes them for GRBL, but lifting them is a parser change this slice does
            // not make, so a g-code round trip drops the channel rather than guessing at it.
            //
            // Whoever does lift them must look at `emit_source_preserving_spans` first: the GRBL power
            // words are *program*-scoped (the `M3` fires once and the closing `M5` once), so a span
            // emitted on its own would switch the beam on and off around itself.
            power: None,
            at_feed: false,
            dwell_s,
            manual_gcode: None,
            orientation,
            control_points: None,
        };
        return Ok(Some(Lifted {
            segment,
            amounts: None,
        }));
    }

    let start = state.pos;
    let end = [
        apply_axis(state.pos[0], motion.x, motion.state.distance_mode, factor),
        apply_axis(state.pos[1], motion.y, motion.state.distance_mode, factor),
        apply_axis(state.pos[2], motion.z, motion.state.distance_mode, factor),
    ];
    let extruded = extrusion(motion, state, factor);
    let amount = |delta: f64| -> Result<Amount, GcodeImportError> {
        let deposited = checked_mm(delta.max(0.0) * state.flow, motion.source_line, "extrusion")?;
        let filament = if delta < 0.0 {
            checked_mm(delta, motion.source_line, "extrusion")?
        } else {
            deposited
        };
        // Both factors are finite by here, but their product need not be: a huge `M221` flow ratio
        // scales a modest `E` into a length that overflows once multiplied by the cross-section.
        let volume = filament_area * deposited;
        if !volume.value().is_finite() {
            return Err(GcodeImportError::new(
                motion.source_line,
                format!("deposited volume is not finite ({})", volume.value()),
            ));
        }
        Ok((filament, volume))
    };
    let (filament, volume) = amount(extruded.counting)?;
    let amounts = if extruded.differ() {
        Some(TwoAmounts {
            counting: (filament, volume),
            resting: amount(extruded.resting)?,
        })
    } else {
        None
    };
    let travel = motion.mode == MotionMode::Rapid || motion.e.is_none();
    let flow = if state.flow == 1.0 {
        None
    } else {
        Some(state.flow)
    };

    let (kind, centre, clockwise, length) = match motion.mode {
        MotionMode::Rapid | MotionMode::Linear => (
            SegmentKind::Line,
            None,
            false,
            checked_mm(point_dist(start, end), motion.source_line, "move length")?,
        ),
        MotionMode::ClockwiseArc | MotionMode::CounterClockwiseArc => {
            let clockwise = motion.mode == MotionMode::ClockwiseArc;
            let arc = arc_geometry(motion, start, end, factor, clockwise)?;
            (
                SegmentKind::Arc,
                Some([
                    checked_mm(arc.centre[0], motion.source_line, "arc centre I")?,
                    checked_mm(arc.centre[1], motion.source_line, "arc centre J")?,
                ]),
                clockwise,
                checked_mm(arc.length, motion.source_line, "arc length")?,
            )
        }
        MotionMode::Dwell => unreachable!("handled above"),
    };

    let start_lengths = lengths(start, motion.source_line)?;
    let end_lengths = lengths(end, motion.source_line)?;
    state.pos = end;

    let segment = Segment {
        start: start_lengths,
        end: end_lengths,
        travel,
        speed,
        length,
        volume,
        filament,
        width: if travel { None } else { width },
        height: if travel { None } else { height },
        kind,
        centre,
        clockwise,
        temperature: state.temperature(),
        fan: state.fan,
        flow,
        tool: state.tool,
        // See the dwell branch: `S`/`M3`/`M5` are not lifted in this slice.
        power: None,
        at_feed: travel && motion.mode != MotionMode::Rapid,
        dwell_s: None,
        manual_gcode: None,
        orientation,
        control_points: None,
    };
    Ok(Some(Lifted { segment, amounts }))
}

fn apply_axis(
    current: Option<f64>,
    value: Option<f64>,
    mode: DistanceMode,
    factor: f64,
) -> Option<f64> {
    match (value, mode) {
        (Some(value), DistanceMode::Absolute) => Some(value * factor),
        (Some(value), DistanceMode::Relative) => Some(current.unwrap_or(0.0) + value * factor),
        (None, _) => current,
    }
}

/// The `E` that one move adds, on each kind of firmware.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Extrusion {
    counting: f64,
    resting: f64,
}

/// Slicers write `E` with five decimals, so amounts that are one unit of the last apart are the same: the
/// parts of a wipe seldom add up to the retraction.
const SAME_AMOUNT_MM: f64 = 1.5e-5;

impl Extrusion {
    fn differ(self) -> bool {
        (self.counting - self.resting).abs() > SAME_AMOUNT_MM
    }
}

/// The filament that `motion` moves, and the coordinate after it.
fn extrusion(motion: &super::MotionRecord, state: &mut LiftState, factor: f64) -> Extrusion {
    let value = motion.e.map(|value| value * factor);
    match (value, motion.state.extrusion_mode) {
        (Some(value), ExtrusionMode::Absolute) => {
            let before = std::mem::replace(&mut state.e, ExtruderCoordinate::at(value));
            Extrusion {
                counting: value - before.counting,
                resting: value - before.resting,
            }
        }
        (value, _) => {
            let value = value.unwrap_or(0.0);
            state.e.counting += value;
            Extrusion {
                counting: value,
                resting: value,
            }
        }
    }
}

fn apply_g92(line: &ParsedGcodeLine, state: &mut LiftState) -> Result<(), GcodeImportError> {
    let factor = unit_factor(line.state_after.units);
    for word in &line.words {
        // `G92` writes the position directly, so an inch conversion that overflows would seed every
        // later move with a non-finite origin. Refuse it here, where the source line is known.
        let scaled = word.value * factor;
        if matches!(word.letter, 'X' | 'Y' | 'Z' | 'E') && !scaled.is_finite() {
            return Err(GcodeImportError::new(
                line.source_line,
                format!(
                    "G92 {}{:e} is not finite after unit conversion",
                    word.letter, word.value
                ),
            ));
        }
        match word.letter {
            'X' => state.pos[0] = Some(scaled),
            'Y' => state.pos[1] = Some(scaled),
            'Z' => state.pos[2] = Some(scaled),
            'E' => state.e = ExtruderCoordinate::at(scaled),
            _ => {}
        }
    }
    Ok(())
}

fn apply_process(command: ProcessCommand, state: &mut LiftState) {
    match command {
        ProcessCommand::NozzleTemperature(temp) => {
            state.shared_temperature = Some(temp);
            if state.hotend.is_none() {
                // It is one of the others that now has this temperature.
                state.tool_temperatures.retain(|_, other| *other == temp);
            }
            state.tool_temperatures.insert(state.hotend, temp);
        }
        ProcessCommand::ToolTemperature { tool, temperature } => {
            state.names_hotends = true;
            // This may be the tool that is active and not known.
            if state.tool_temperatures.get(&None) != Some(&temperature) {
                state.tool_temperatures.remove(&None);
            }
            state.tool_temperatures.insert(Some(tool), temperature);
        }
        ProcessCommand::Fan(speed) => state.fan = Some(speed),
        ProcessCommand::Flow(ratio) => state.flow = ratio,
        ProcessCommand::Tool(index) => {
            state.tool = Some(index);
            if index < FIRST_PSEUDO_TOOL {
                state.hotend = Some(index);
            }
        }
    }
}

/// Build a [`Length`] from a value the importer *computed*, refusing a non-finite result.
///
/// The word scanner rejects a non-finite word, but the arithmetic between it and the IR can still
/// overflow a finite one: `G20` scales every coordinate by 25.4, and `point_dist` squares the
/// deltas. `Length::mm` only *asserts* finiteness (and only in debug builds), so an overflow here
/// would panic a debug consumer and put `Length(inf)` in the IR of a release one — this is the
/// ingress-side enforcement that assertion documents.
fn checked_mm(value: f64, source_line: usize, what: &str) -> Result<Length, GcodeImportError> {
    Length::try_mm(value).ok_or_else(|| {
        GcodeImportError::new(source_line, format!("{what} is not finite ({value})"))
    })
}

fn lengths(
    pos: [Option<f64>; 3],
    source_line: usize,
) -> Result<[Option<Length>; 3], GcodeImportError> {
    const AXES: [&str; 3] = ["coordinate X", "coordinate Y", "coordinate Z"];
    let mut out = [None; 3];
    for (axis, value) in pos.iter().enumerate() {
        if let Some(value) = value {
            out[axis] = Some(checked_mm(*value, source_line, AXES[axis])?);
        }
    }
    Ok(out)
}

fn point_dist(a: [Option<f64>; 3], b: [Option<f64>; 3]) -> f64 {
    let mut sq = 0.0;
    for axis in 0..3 {
        if let (Some(a), Some(b)) = (a[axis], b[axis]) {
            let delta = b - a;
            sq += delta * delta;
        }
    }
    libm::sqrt(sq)
}

#[derive(Debug, Clone, Copy)]
struct ArcGeometry {
    centre: [f64; 2],
    length: f64,
}

fn arc_geometry(
    motion: &super::MotionRecord,
    start: [Option<f64>; 3],
    end: [Option<f64>; 3],
    factor: f64,
    clockwise: bool,
) -> Result<ArcGeometry, GcodeImportError> {
    let (Some(sx), Some(sy), Some(ex), Some(ey)) = (start[0], start[1], end[0], end[1]) else {
        return Err(GcodeImportError::new(
            motion.source_line,
            "arc import needs defined start and end X/Y",
        ));
    };
    let cx = sx + motion.i.unwrap_or(0.0) * factor;
    let cy = sy + motion.j.unwrap_or(0.0) * factor;
    let radius = libm::hypot(sx - cx, sy - cy);
    if !radius.is_finite() || radius <= 0.0 {
        return Err(GcodeImportError::new(
            motion.source_line,
            "arc import needs a non-zero I/J centre offset",
        ));
    }
    let end_radius = libm::hypot(ex - cx, ey - cy);
    let radius_delta = (radius - end_radius).abs();
    let tolerance = 1e-6 * radius.max(end_radius).max(1.0);
    if !end_radius.is_finite() || end_radius <= 0.0 || radius_delta > tolerance {
        return Err(GcodeImportError::new(
            motion.source_line,
            format!("arc import endpoint radius differs from start radius by {radius_delta:.6} mm"),
        ));
    }
    let start_a = libm::atan2(sy - cy, sx - cx);
    let end_a = libm::atan2(ey - cy, ex - cx);
    let mut swept = Angle(if clockwise {
        start_a - end_a
    } else {
        end_a - start_a
    }) % TAU;
    if swept <= Angle::ZERO {
        swept = swept + Angle(TAU);
    }
    let dz = match (start[2], end[2]) {
        (Some(start), Some(end)) => end - start,
        _ => 0.0,
    };
    let planar = (Length::mm(radius) * swept).value();
    Ok(ArcGeometry {
        centre: [cx, cy],
        length: libm::hypot(planar, dz),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::EmitParams;
    use crate::emit::FirmwareFlavor;
    use crate::ir::SegmentKind;
    use crate::{simulate, verify, Contracts};

    #[test]
    fn imports_linear_moves_with_relative_extrusion() {
        let tp = import_gcode(
            "M83\nG1 X0 Y0 Z0.2 F9000\nG1 X10 E1.5 F1200\n",
            &GcodeImportParams {
                line_width: Some(0.45),
                layer_height: Some(0.2),
                ..GcodeImportParams::default()
            },
        )
        .unwrap();
        assert_eq!(tp.segments.len(), 2);
        assert!(tp.segments[0].travel);
        assert!(!tp.segments[1].travel);
        assert_eq!(tp.segments[1].start[0], Some(Length::mm(0.0)));
        assert_eq!(tp.segments[1].end[0], Some(Length::mm(10.0)));
        assert_eq!(tp.segments[1].filament, Length::mm(1.5));
        assert_eq!(tp.segments[1].width, Some(Length::mm(0.45)));
        assert_eq!(tp.segments[1].height, Some(Length::mm(0.2)));
    }

    #[test]
    fn imported_process_state_is_attached_to_lifted_segments() {
        let tp = import_gcode(
            "M104 S210\nM106 S128\nM221 S90\nT1\nM83\nG1 X10 E1 F1200\n",
            &GcodeImportParams {
                line_width: Some(0.45),
                layer_height: Some(0.2),
                ..GcodeImportParams::default()
            },
        )
        .unwrap();
        assert_eq!(tp.segments.len(), 1);
        let segment = &tp.segments[0];
        assert_eq!(segment.temperature, Some(210.0));
        assert_eq!(segment.fan, Some(128.0 / 255.0));
        assert_eq!(segment.flow, Some(0.9));
        assert_eq!(segment.tool, Some(1));
        assert!((segment.filament.value() - 0.9).abs() < 1e-12);
    }

    #[test]
    fn imported_nozzle_temperature_satisfies_cold_extrusion_guard() {
        let tp = import_gcode(
            "M104 S210\nM109 S210\nM83\nG1 X0 Y0 Z0.2 F9000\nG1 X10 E1 F1200\n",
            &GcodeImportParams {
                line_width: Some(0.45),
                layer_height: Some(0.2),
                ..GcodeImportParams::default()
            },
        )
        .unwrap();
        let report = verify(
            &tp,
            &Contracts {
                min_temp: Some(180.0),
                ..Contracts::default()
            },
        );
        assert!(
            !report.findings.iter().any(|f| f.rule == "cold-extrusion"),
            "hot imported G-code should not be flagged: {:?}",
            report.findings
        );
    }

    /// An E-only prime move is *timed* — it takes 1 s to push 5 mm of filament at F300, and dropping
    /// it from the clock would understate every program that primes. `simulate` therefore still counts
    /// it, including in `max_flow_rate`.
    ///
    /// The `max-flow` **rule** does not, and that is the deliberate split this test pins. The rule
    /// states a *deposition rate* limit, and this move deposits nothing along any path: the filament is
    /// only travelling through the feed path (`verify::traverses_path`). Against a real Ender-3 profile
    /// this one pattern produced 813 identical 96.211 mm³/s errors on a healthy 108k-segment print.
    ///
    /// The consequence is that `simulate`'s descriptive `max_flow_rate` metric and the rule now scope
    /// differently. That is recorded in `docs/14` rather than fixed here: the metric's segment domain is
    /// what `formal/Dry/Semantics/SimulateMetrics.lean` and its refinement corpus model, so narrowing it
    /// is a formal-artifact change and not a verifier one.
    #[test]
    fn e_only_prime_moves_are_timed_but_deposit_along_no_path() {
        let tp = import_gcode("M83\nG1 E5 F300\n", &Default::default()).unwrap();
        let metrics = simulate(&tp);
        assert_eq!(metrics.segment_count, 1);
        assert!((metrics.total_time_s.value() - 1.0).abs() < 1e-12);
        assert!(metrics.max_flow_rate.value() > 12.0);

        let report = verify(
            &tp,
            &Contracts {
                max_flow: Some(1.0),
                ..Contracts::default()
            },
        );
        assert!(
            report.evaluated(crate::verify::RuleId::MaxFlow),
            "the ceiling must be in force for the absence below to mean anything"
        );
        assert!(
            !report.findings.iter().any(|f| f.rule == "max-flow"),
            "a prime move deposits along no path: {:?}",
            report.findings
        );
    }

    #[test]
    fn mapped_import_tracks_segment_source_lines() {
        let imported = import_gcode_with_map(
            "; header\nM83\nG1 X0 Y0 Z0.2 F9000\nM104 S210\nG1 X10 E1.5 F1200\n",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(imported.toolpath.segments.len(), 2);
        assert_eq!(imported.segment_source_lines, vec![3, 5]);
        assert_eq!(imported.source_line_for_segment(1), Some(5));
        assert_eq!(imported.segment_for_source_line(5), Some(1));
        assert_eq!(imported.source_line_for_segment(2), None);
    }

    #[test]
    fn mapped_import_tracks_commands_the_verifier_cannot_model() {
        let imported = import_gcode_with_map("G1 X1\nG28 X Y\nM84\n", &Default::default()).unwrap();
        assert_eq!(imported.toolpath.segments.len(), 1);
        assert_eq!(
            imported.unmodeled_commands,
            vec![
                UnmodeledGcode {
                    source_line: 2,
                    command: "G28".to_string(),
                    raw: "G28 X Y".to_string(),
                },
                UnmodeledGcode {
                    source_line: 3,
                    command: "M84".to_string(),
                    raw: "M84".to_string(),
                },
            ]
        );
    }

    #[test]
    fn motion_spans_split_on_non_motion_source_lines() {
        let imported = import_gcode_with_map(
            "; header\nM83\nG1 X0 Y0 Z0.2 F9000\nG1 X1\nM104 S210\nG1 X2\nG1 X3\n",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            imported.motion_spans(),
            vec![
                GcodeMotionSpan {
                    first_source_line: 3,
                    last_source_line: 4,
                    first_segment: 0,
                    segment_count: 2,
                },
                GcodeMotionSpan {
                    first_source_line: 6,
                    last_source_line: 7,
                    first_segment: 2,
                    segment_count: 2,
                },
            ]
        );
    }

    #[test]
    fn source_preserving_emit_splices_only_motion_lines() {
        let imported = import_gcode_with_map(
            "; header\nM83\nG1 X0 Y0 Z0.2 F9000 ; move\nM104 S210\nG1 X10 E1.5 F1200\n",
            &Default::default(),
        )
        .unwrap();
        let lines = imported
            .emit_source_preserving(&imported.toolpath, &EmitParams::default())
            .unwrap();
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
    fn source_preserving_emit_keeps_feedrate_only_lines() {
        let imported = import_gcode_with_map(
            "M83\nG1 X0 Y0 Z0.2 F9000\nF1200\nG1 X10 E1\n",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(imported.segment_source_lines, vec![2, 4]);

        let lines = imported
            .emit_source_preserving(&imported.toolpath, &EmitParams::default())
            .unwrap();
        assert_eq!(lines[5], "F1200");
        assert_eq!(lines[6], "G21");
        assert_eq!(lines[7], "G90");
        assert_eq!(lines[8], "M83");
        assert!(lines[9].starts_with("G1 "));
    }

    /// The RS-274 frame belongs to the program, not to a span: a caller handing a cnc profile's
    /// `EmitParams` straight to the rewrite path must not get a preamble spliced into every span.
    ///
    /// The same applies to the *modal* prologue the emitter synthesises: `M83`/`M82`/`G92 E`/`M221`
    /// address a filament axis that an RS-274 controller does not have, and an unknown M-code aborts
    /// the program on LinuxCNC/Fanuc. Asserting only on the frame lines let that regression pass
    /// unseen.
    ///
    /// **Scope: emitter-synthesised lines only.** `splice_motion_spans` copies every source line
    /// *outside* a motion span through verbatim — that is this function's contract — so a Marlin
    /// source's own `M104 S210`/`M106`/`M221 S90` still reaches an RS-274 rewrite. The fixture below
    /// carries `M104 S210` and the output retains it; the assertions are worded to let it through on
    /// purpose. Filtering that echo fights the source-preserving contract and is a separate
    /// decision — what is pinned here is only that the *emitter* contributes no filament-axis modal
    /// of its own.
    #[test]
    fn source_preserving_emit_never_splices_the_cnc_frame() {
        let imported = import_gcode_with_map(
            "; header\nG1 X0 Y0 Z0.2 F9000\nM104 S210\nG1 X10 F1200\n",
            &Default::default(),
        )
        .unwrap();
        let framed = EmitParams {
            flavor: crate::emit::FirmwareFlavor::Rs274,
            cnc_frame: Some(crate::emit::CncFrame {
                wcs: Some(54),
                tool: Some(1),
                spindle_rpm: Some(10000.0),
                coolant: Some(true),
            }),
            ..EmitParams::default()
        };
        let lines = imported
            .emit_source_preserving(&imported.toolpath, &framed)
            .unwrap();
        // Non-vacuity: every assertion below is negative, so an empty `lines` would satisfy all of
        // them. Pin that the rewrite actually produced the span's motion first.
        assert!(
            lines.iter().any(|line| line == "G1 F9000 X0 Y0 Z0.2"),
            "the rewritten span lost its motion: {lines:?}"
        );
        for frame_line in ["G21 G17 G90", "G54", "T1 M6", "S10000 M3", "M8"] {
            assert!(
                !lines.iter().any(|line| line == frame_line),
                "frame line {frame_line:?} spliced into a rewritten span: {lines:?}"
            );
        }
        // No filament-axis modal *synthesised by the emitter* reaches an RS-274 program either.
        // Source lines echoed through from outside the motion spans are out of scope (see above):
        // this fixture's own `M104 S210` survives, and these patterns are exact enough not to catch
        // an echoed `M221 S90` — only the `M221 S100` the emitter would write itself.
        for line in &lines {
            assert!(
                !(line == "M83"
                    || line == "M82"
                    || line == "M221 S100"
                    || line.starts_with("G92 E")),
                "extruder modal {line:?} spliced into an RS-274 span: {lines:?}"
            );
        }
        // and no motion line carries an E word
        assert!(
            !lines.iter().any(|line| line
                .split(' ')
                .any(|word| word.starts_with('E') && word.len() > 1)),
            "E word in an RS-274 rewrite: {lines:?}"
        );
        // the same rewrite under absolute E must not reintroduce `M82`/`G92 E`
        let absolute = imported
            .emit_source_preserving(
                &imported.toolpath,
                &EmitParams {
                    relative_e: false,
                    ..framed.clone()
                },
            )
            .unwrap();
        assert!(
            !absolute
                .iter()
                .any(|line| line == "M82" || line.starts_with("G92 E")),
            "absolute-E modal spliced into an RS-274 span: {absolute:?}"
        );
        // and the rewrite still lines up with the unframed params
        assert_eq!(
            lines,
            imported
                .emit_source_preserving(
                    &imported.toolpath,
                    &EmitParams {
                        cnc_frame: None,
                        ..framed.clone()
                    }
                )
                .unwrap()
        );
    }

    #[test]
    fn source_preserving_emit_resets_flow_multiplier() {
        let imported =
            import_gcode_with_map("M221 S90\nM83\nG1 X10 E1 F1200\n", &Default::default()).unwrap();
        let lines = imported
            .emit_source_preserving(&imported.toolpath, &EmitParams::default())
            .unwrap();
        assert_eq!(lines[0], "M221 S90");
        assert!(lines.iter().any(|line| line == "M221 S100"));
        assert!(lines.iter().any(|line| line == "G1 F1200 X10 E0.9"));
    }

    #[test]
    fn source_preserving_absolute_e_realigns_after_g92() {
        let imported = import_gcode_with_map(
            "M82\nG1 X10 E1 F1200\nG92 E0\nG1 X20 E1 F1200\n",
            &Default::default(),
        )
        .unwrap();
        let lines = imported
            .emit_source_preserving(
                &imported.toolpath,
                &EmitParams {
                    relative_e: false,
                    ..EmitParams::default()
                },
            )
            .unwrap();

        assert_eq!(lines[0], "M82");
        assert_eq!(lines[4], "G92 E0");
        assert_eq!(lines[5], "G1 F1200 X10 E1");
        assert_eq!(lines[6], "G92 E0");
        assert_eq!(lines[10], "G92 E0");
        assert_eq!(lines[11], "G1 X20 E1");
    }

    /// A `robot-krl` profile reaching the source-preserving rewrite is refused, not spliced.
    ///
    /// Reachable from `dry rewrite-gcode --profile '{"firmware":{"flavor":"robot-krl"}}'`. Each
    /// per-span emission would be a whole `DEF`/`END` module, so splicing them into a g-code file
    /// produces neither a g-code program nor a loadable KUKA one.
    #[test]
    fn a_krl_flavor_refuses_the_source_preserving_rewrite() {
        let imported =
            import_gcode_with_map("G1 X0 Y0 Z0.2 F1200\nG1 X10\n", &Default::default()).unwrap();
        let err = imported
            .emit_source_preserving(
                &imported.toolpath,
                &EmitParams {
                    flavor: crate::emit::FirmwareFlavor::RobotKrl,
                    ..EmitParams::default()
                },
            )
            .expect_err("a KRL flavor must not reach the splice");
        assert!(format!("{err}").contains("not defined for KRL"), "{err}");
    }

    #[test]
    fn span_splice_allows_motion_count_changes() {
        let imported = import_gcode_with_map(
            "; header\nM83\nG1 X0 Y0 Z0.2 F9000\nG1 X1\nM104 S210\nG1 X2\nG1 X3\n",
            &Default::default(),
        )
        .unwrap();
        let lines = imported
            .splice_motion_spans(&[
                vec!["G0 X0 Y0 Z0.2".to_string()],
                vec![
                    "G1 X2".to_string(),
                    "G1 X2.5".to_string(),
                    "G1 X3".to_string(),
                ],
            ])
            .unwrap();
        assert_eq!(
            lines,
            vec![
                "; header",
                "M83",
                "G0 X0 Y0 Z0.2",
                "M104 S210",
                "G1 X2",
                "G1 X2.5",
                "G1 X3",
            ]
        );
    }

    #[test]
    fn a_file_whose_filament_rests_on_an_unstated_mode_of_e_says_where() {
        let unstated = |source: &str, flavor| {
            let mut imported = import_gcode_with_map(source, &Default::default()).unwrap();
            imported.read_as(flavor);
            imported.unstated_e_mode()
        };
        for (source, line) in [
            ("G92 E0\nG1 X10 E1\nG1 X20 E2\n", Some(3)),
            ("G92 E5\nG1 X10 E6\n", Some(2)),
            // No filament as absolute, 1 mm as relative.
            ("G1 X10 E1\nG1 X20 E1\n", Some(2)),
            ("G1 E1\nG1 E1\n", Some(2)),
            // Too late.
            ("G1 X10 E1\nG1 X20 E2\nM82\nG1 X30 E3\n", Some(2)),
            ("G1 X10 E1\nG1 X20 E2 M83\nG1 X30 E3\n", Some(2)),
            // A text is no mode, and only a move has filament.
            ("; M83\nM117 M83\nG1 E1\nM92 E400\nG1 E2\n", Some(5)),
            // The same in both modes, as Bambu primes before its `M83`.
            (
                "G92 E0\nG1 E50\nG92 E0\nG1 E-0.5\nM83\nG1 E2\nG1 E2\n",
                None,
            ),
            ("M82\nG1 X10 E1\nG1 X20 E2\n", None),
            ("G21 G90 M83\nG1 X10 E1\nG1 X20 E1\n", None),
            ("G1 E1\nM83 G1 X10 E1\nG1 X20 E1\n", None),
            ("G1 E1\nG1 X5 M82\nG1 X10 E2\n", None),
            ("G21\nG1 X10 Y10\nG1 X20\nM104 S200\n", None),
        ] {
            for flavor in [
                None,
                Some(FirmwareFlavor::Klipper),
                Some(FirmwareFlavor::Duet),
            ] {
                assert_eq!(unstated(source, flavor), line, "{flavor:?}: {source}");
            }
        }
        // On Marlin `G90` and `G91` set it.
        for (source, line) in [
            ("G1 E1\nG90\nG1 E2\n", None),
            ("G1 E1\nG1 E2\nG90\n", Some(2)),
        ] {
            let marlin = unstated(source, Some(FirmwareFlavor::Marlin));
            assert_eq!(marlin, line, "{source}");
            assert!(unstated(source, None).is_some(), "{source}");
        }
        // A caller that says relative has said it.
        let relative = GcodeImportParams {
            relative_e: true,
            ..Default::default()
        };
        let imported = import_gcode_with_map("G1 E1\nG1 E2\n", &relative).unwrap();
        assert_eq!(imported.unstated_e_mode(), None);
    }

    #[test]
    fn an_absolute_e_after_a_relative_one_is_reported() {
        let reported = |source: &str| {
            let imported = import_gcode_with_map(source, &GcodeImportParams::default()).unwrap();
            let lines: Vec<_> = (imported.unmodeled_commands.iter())
                .map(|command| (command.source_line, command.command.clone()))
                .collect();
            let filament: Vec<_> = (imported.toolpath.segments.iter())
                .map(|segment| segment.filament.value())
                .collect();
            (lines, filament)
        };
        let g1 = |line| vec![(line, "G1".to_string())];
        assert_eq!(
            reported("M83\nG1 X10 E5\nM82\nG1 X20 E6\nG1 X30 E7\n"),
            (g1(4), vec![5.0, 1.0, 1.0])
        );
        assert_eq!(
            reported("M83\nG1 X10 E-5\nM82\nG1 X20 E6\n"),
            (g1(4), vec![-5.0, 11.0])
        );
        for ordinary in [
            "M82\nG92 E0\nG1 X10 E5\nG92 E0\nG1 X20 E5\n",
            "M83\nG92 E0\nG1 X10 E5\nG1 X20 E5\n",
            "M83\nG1 X10 E5\nG92 E0\nM82\nG1 X20 E5\n",
            "M82\nG1 X10 E5\nM83\nG1 E-.8\nG1 X20\nG1 E.8\nM82\nG1 X30 E6\n",
            "M83\nG1 X10 E5\nM82\nG4 P5 E6\nG1 X20\n",
            // The parts of a wipe rarely add up to the retraction.
            "M82\nG1 X10 E5\nM83\nG1 E-.8\nG1 X20 E.79999\nM82\nG1 X30 E6\n",
        ] {
            assert_eq!(reported(ordinary).0, [], "{ordinary}");
        }
        let wipe = "M82\nG1 X10 E5\nM83\nG1 E-.8\nG1 X20 E.7999\nM82\nG1 X30 E6\n";
        assert_eq!(reported(wipe).0, g1(7));
        // One unit of the last decimal is the same amount, two are not.
        assert_eq!(reported(&wipe.replace(".7999", ".79998")).0, g1(7));
        // The line has no `G`, so it is named by its `E`.
        let bare = "M83\nG1 X10 E5\nM82\nX20 E6\n";
        assert_eq!(reported(bare).0, vec![(4, "E6".to_string())]);
        // The reason stands beside other commands too, and with an arc that has no form in the IR.
        let beside = "M83\nG1 X10 E5\nM82\nG1 X20 E6 M106 S5\n";
        let imported = import_gcode_with_map(beside, &GcodeImportParams::default()).unwrap();
        assert!(imported.unclear_amount(4).is_some());
        let arc = "M83\nG1 X10 Y0 Z1 E5\nM82\nG18 G2 X20 Z1 I5 K0 E6\n";
        let imported = import_gcode_with_map(arc, &GcodeImportParams::default()).unwrap();
        assert_eq!(imported.toolpath.segments.len(), 1);
        assert!(imported.unclear_amount(4).is_some());
        // Read as one firmware, only what has another reason stays reported.
        let own_line = "M83\nG1 X10 Y0 Z1 E5\nM82\nG18\nG2 X20 Z1 I5 K0 E6\n";
        for (source, left) in [(beside, 1), (arc, 1), (own_line, 2), (bare, 0)] {
            for flavor in [
                FirmwareFlavor::Klipper,
                FirmwareFlavor::Marlin,
                FirmwareFlavor::Duet,
            ] {
                let mut imported = import_gcode_with_map(source, &Default::default()).unwrap();
                imported.read_as(Some(flavor));
                assert_eq!(imported.unmodeled_commands.len(), left, "{source}");
                assert!(imported.unclear_amount(4).is_none());
            }
        }
        assert_eq!(
            reported("G1 X20 E10\nM83\nG1 E-5\nM82\nG1 E2\n"),
            (g1(5), vec![10.0, -5.0, -3.0])
        );
    }

    /// Whether the `M83` holds for the move beside it depends on the machine, also where `M6` speaks for a mill.
    #[test]
    fn a_mode_beside_an_extruding_move_is_reported() {
        for end in ["", "M6 T0\n"] {
            let source = format!("M82\nG1 X20 E1000\nG1 X33 E1001 M83\n{end}");
            let imported = import_gcode_with_map(&source, &GcodeImportParams::default()).unwrap();
            let lines: Vec<_> = (imported.unmodeled_commands.iter())
                .map(|command| command.source_line)
                .collect();
            assert!(lines.contains(&3), "{end}: {lines:?}");
        }
    }

    #[test]
    fn imports_absolute_extrusion_and_g92() {
        let tp = import_gcode("G92 E0\nG1 X5 E0.4\nG1 X10 E0.7\n", &Default::default()).unwrap();
        assert_eq!(tp.segments.len(), 2);
        assert_eq!(tp.segments[0].filament, Length::mm(0.4));
        assert!((tp.segments[1].filament.value() - 0.3).abs() < 1e-12);
    }

    #[test]
    fn imports_arcs_with_ij_offsets() {
        let tp = import_gcode(
            "G1 X10 Y0 Z0.2\nG3 X0 Y10 I-10 J0 E1\n",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(tp.segments.len(), 2);
        let arc = &tp.segments[1];
        assert_eq!(arc.kind, SegmentKind::Arc);
        assert_eq!(arc.centre, Some([Length::mm(0.0), Length::mm(0.0)]));
        assert!((arc.length.value() - std::f64::consts::FRAC_PI_2 * 10.0).abs() < 1e-9);
    }

    #[test]
    fn imports_robot_krl_arc_words_and_wait() {
        let tp = import_gcode(
            "PTP V1500 X10 Y20\nLIN X20 Y20\nCIRC X20 Y30 C0 D5\nWAIT 1.5\n",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(tp.segments.len(), 4);

        assert_eq!(tp.segments[0].kind, SegmentKind::Line);
        assert_eq!(tp.segments[0].speed, crate::units::Feedrate(1500.0));
        assert_eq!(tp.segments[0].start, [None, None, None]);
        assert_eq!(tp.segments[0].end[0], Some(Length::mm(10.0)));
        assert_eq!(tp.segments[0].end[1], Some(Length::mm(20.0)));

        assert_eq!(tp.segments[1].kind, SegmentKind::Line);
        assert_eq!(tp.segments[1].end[0], Some(Length::mm(20.0)));

        assert_eq!(tp.segments[2].kind, SegmentKind::Arc);
        assert!(tp.segments[2].clockwise);
        assert_eq!(
            tp.segments[2].centre,
            Some([Length::mm(20.0), Length::mm(25.0)])
        );

        assert_eq!(tp.segments[3].kind, SegmentKind::Dwell);
        assert_eq!(tp.segments[3].dwell_s, Some(1.5));
    }

    #[test]
    fn rejects_arcs_whose_end_is_not_on_the_radius() {
        let err = import_gcode("G1 X10 Y0\nG3 X1 Y1 I-10 J0\n", &Default::default()).unwrap_err();
        assert_eq!(err.source_line, 2);
        assert!(err.message.contains("endpoint radius differs"));
    }

    #[test]
    fn converts_inches_to_mm() {
        let tp = import_gcode("G20\nM83\nG1 X1 E0.1 F60\n", &Default::default()).unwrap();
        assert_eq!(tp.segments[0].end[0], Some(Length::mm(25.4)));
        assert_eq!(tp.segments[0].filament, Length::mm(2.54));
        assert_eq!(tp.segments[0].speed, Feedrate(1524.0));
    }

    #[test]
    fn dwell_imports_as_dwell_segment_without_becoming_modal_motion() {
        let tp = import_gcode("G1 X1\nG4 S2\nX2\n", &Default::default()).unwrap();
        assert_eq!(tp.segments.len(), 3);
        assert_eq!(tp.segments[1].kind, SegmentKind::Dwell);
        assert_eq!(tp.segments[1].dwell_s, Some(2.0));
        assert_eq!(tp.segments[2].kind, SegmentKind::Line);
        assert_eq!(tp.segments[2].end[0], Some(Length::mm(2.0)));
    }

    #[test]
    fn dwell_imports_from_ms_g4_p_word() {
        let tp = import_gcode("G1 X1\nG4 P1500\nX2\n", &Default::default()).unwrap();
        assert_eq!(tp.segments.len(), 3);
        assert_eq!(tp.segments[1].kind, SegmentKind::Dwell);
        assert_eq!(tp.segments[1].dwell_s, Some(1.5));
        assert_eq!(tp.segments[2].kind, SegmentKind::Line);
        assert_eq!(tp.segments[2].end[0], Some(Length::mm(2.0)));
    }

    /// A source-preserving rewrite takes a **caller-supplied** replacement toolpath, so the power
    /// channel can reach it even though `import_gcode` never produces one. It must be refused in so
    /// many words: the modal prologue cannot restore a channel `lift` does not track, and the
    /// per-span line accounting silently disagrees with the flat stream about the trailing `M5`
    /// (with powers `[600, 600]` it used to fail as `internal rewrite line accounting failed`, and
    /// with `[600, 0]` it used to *succeed* with a span whose beam state came from luck).
    #[test]
    fn source_preserving_emit_refuses_a_power_bearing_rewrite() {
        let imported = import_gcode_with_map(
            "G1 X0 Y0 Z0.2 F1500\n; a comment splits the motion into two spans\nG1 X10\n",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(imported.motion_spans().len(), 2);
        let grbl = EmitParams {
            flavor: crate::emit::FirmwareFlavor::Grbl,
            ..EmitParams::default()
        };

        for powers in [[Some(600.0), Some(600.0)], [Some(600.0), Some(0.0)]] {
            let mut replacement = imported.toolpath.clone();
            for (segment, power) in replacement.segments.iter_mut().zip(powers) {
                segment.power = power;
            }
            let error = imported
                .emit_source_preserving(&replacement, &grbl)
                .expect_err("a power-bearing rewrite must be refused");
            let text = error.to_string();
            assert!(
                text.contains("power channel") && text.contains("segment 0"),
                "the refusal must name the channel and the segment, got: {text}"
            );
            assert!(
                !text.contains("internal"),
                "the refusal must not be shaped like an internal error: {text}"
            );
        }

        // The same rewrite without the channel is unaffected.
        imported
            .emit_source_preserving(&imported.toolpath, &grbl)
            .expect("a power-free rewrite still splices");
    }
}
