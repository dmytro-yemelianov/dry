//! What a source-preserving rewrite may rely on, and the spans it writes.
//!
//! The rewrite replaces motion and copies every other line. The copied lines still run, so two things
//! have to hold at every border between the two:
//!
//! * **The rewriter only relies on what the file establishes.** A line in between may home the machine,
//!   move its origin, change tools or run a macro. After it a position is unknown until the source
//!   states it again, whatever the importer last lifted.
//! * **A copied line runs in the state it was written for.** The spans are written in millimetres and
//!   absolute coordinates, so units, distance mode, extruder mode, extruder coordinate, flow and
//!   feedrate go back to the source's own after each span.
//!
//! A span whose meaning depends on something unknown (a relative move from an unknown place, say) has
//! no absolute form, so it is copied too.

use super::lift::{GcodeImportError, GcodeMotionSpan, ImportedGcode};
use super::{
    rounded_code, DistanceMode, ExtrusionMode, GcodeModalState, GcodeRecord, MotionMode,
    ParsedGcodeLine, StateCommand, UnitMode,
};
use crate::emit::{emit_span, format_number, EmitParams, FirmwareFlavor, ModalState};
use crate::ir::{Segment, SegmentKind, Toolpath};
use crate::units::{Feedrate, Length};

/// Which of the importer's running values the source has actually established.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Known {
    pos: [bool; 3],
    e: bool,
    flow: bool,
    feed: bool,
}

/// The source program's own state between two lines.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SourceState {
    modes: GcodeModalState,
    known: Known,
    /// Extruder coordinate (mm) and feedrate (mm/min) as lifted.
    e: f64,
    feedrate: Option<f64>,
    flow: f64,
}

/// What one source line does to anything the rewriter remembers about the controller.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct LineTraits {
    /// Axes whose coordinate may differ after the line.
    moves: [bool; 3],
    resets_e: bool,
    resets_feed: bool,
    states_motion: bool,
    states_e: bool,
    /// The line has no equivalent in absolute millimetres.
    opaque: bool,
}

/// Per-line context recorded by the import; one more state than there are lines.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SourceContext {
    states: Vec<SourceState>,
    lines: Vec<LineTraits>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Effect {
    None,
    /// The position or its origin may change.
    Position,
    /// Nothing can be said about the machine afterwards.
    Everything,
}

/// The effect of a line's commands other than modelled motion, `G92` and the modes.
///
/// The list of harmless commands is closed. A command that is not on it may do anything.
fn effect_of(line: &ParsedGcodeLine) -> Effect {
    let has_m = line.words.iter().any(|word| word.letter == 'M');
    let mut effect = Effect::None;
    for word in &line.words {
        let this = match (word.letter, rounded_code(word.value)) {
            ('G', Some(0..=4 | 17 | 20 | 21 | 40 | 61 | 64 | 80 | 90 | 91 | 94)) => Effect::None,
            // Homing, the machine frame, tool-length and work offsets, position reset.
            ('G', Some(28 | 30 | 43 | 49 | 53..=59 | 92)) => Effect::Position,
            ('G', _) => Effect::Everything,
            (
                'M',
                Some(
                    3 | 4 | 5 | 7 | 8 | 9 | 73 | 82 | 83 | 104 | 105 | 106 | 107 | 109 | 110 | 115
                    | 117 | 118 | 140 | 141 | 190 | 191 | 201 | 203 | 204 | 205 | 220 | 400 | 572
                    | 593 | 900,
                ),
            ) => Effect::None,
            ('M', Some(221)) if line.words.iter().any(|word| word.letter == 'S') => Effect::None,
            ('M', _) => Effect::Everything,
            // On an `M` line `T` is a parameter (`M204 T4000`).
            ('T', _) if !has_m => Effect::Everything,
            _ => Effect::None,
        };
        effect = match (effect, this) {
            (Effect::Everything, _) | (_, Effect::Everything) => Effect::Everything,
            (Effect::Position, _) | (_, Effect::Position) => Effect::Position,
            _ => Effect::None,
        };
    }
    effect
}

/// The feedrate word of a line that commands nothing else (`F1200`, `G90 F1200`).
///
/// It is modal for the moves that follow. An `F` on an `M` line or an unmodelled command is that
/// command's own parameter.
pub(super) fn standalone_feedrate(line: &ParsedGcodeLine) -> Option<f64> {
    if matches!(line.record, GcodeRecord::Motion(_))
        || effect_of(line) != Effect::None
        || line.words.iter().any(|word| word.letter == 'M')
    {
        return None;
    }
    word(line, 'F')
}

fn word(line: &ParsedGcodeLine, letter: char) -> Option<f64> {
    super::word_value(&line.words, letter)
}

impl SourceContext {
    pub(super) fn new(modes: GcodeModalState) -> Self {
        SourceContext {
            states: vec![SourceState {
                modes,
                // A job starts with the extruder at 0 and the flow at 100 %. Where the axes are, and
                // how fast they last moved, is up to whatever ran before.
                known: Known {
                    pos: [false; 3],
                    e: true,
                    flow: true,
                    feed: false,
                },
                e: 0.0,
                feedrate: None,
                flow: 1.0,
            }],
            lines: Vec::new(),
        }
    }

    /// Record one line, with the importer's running values after it.
    pub(super) fn push(
        &mut self,
        line: &ParsedGcodeLine,
        e: f64,
        feedrate: Option<f64>,
        flow: f64,
    ) {
        let before = self.states[self.states.len() - 1];
        let mut known = before.known;
        let relative = line.state_after.distance_mode == DistanceMode::Relative;
        let axis_words = ['X', 'Y', 'Z'].map(|letter| word(line, letter).is_some());
        let states_e = word(line, 'E').is_some();
        let states_feed = word(line, 'F').is_some() || word(line, 'V').is_some();
        let mut traits = LineTraits::default();
        let mut effect = effect_of(line);

        match &line.record {
            GcodeRecord::Motion(motion) => {
                let is_arc = matches!(
                    motion.mode,
                    MotionMode::ClockwiseArc | MotionMode::CounterClockwiseArc
                );
                let from_unknown =
                    (0..3).any(|axis| relative && axis_words[axis] && !known.pos[axis]);
                // An arc needs its start in the plane, and its start height if it climbs.
                let arc_from_unknown =
                    is_arc && !(known.pos[0] && known.pos[1] && (known.pos[2] || !axis_words[2]));
                // `G91` makes `E` relative as well on Marlin 2 and Klipper, and not on others.
                let absolute_e = line.state_after.extrusion_mode == ExtrusionMode::Absolute;
                let unclear_e = states_e && absolute_e && (relative || !known.e);
                traits.opaque =
                    effect != Effect::None || from_unknown || arc_from_unknown || unclear_e;
                traits.states_motion = line.words.iter().any(|word| {
                    word.letter == 'G' && matches!(rounded_code(word.value), Some(0..=4))
                });
                traits.states_e = states_e;
                if !relative {
                    for (known, stated) in known.pos.iter_mut().zip(axis_words) {
                        *known |= stated;
                    }
                }
                if states_e && absolute_e {
                    known.e = !relative;
                }
                known.feed |= states_feed;
            }
            GcodeRecord::State(StateCommand::SetPosition)
                if states_e || axis_words.contains(&true) =>
            {
                effect = Effect::None;
                for (known, stated) in known.pos.iter_mut().zip(axis_words) {
                    *known |= stated;
                }
                known.e |= states_e;
                traits.moves = axis_words;
                traits.resets_e = states_e;
            }
            GcodeRecord::Process(super::ProcessCommand::Flow(_)) => known.flow = true,
            // Axis words that belong to no command this parser knows.
            GcodeRecord::Comment if axis_words.contains(&true) => effect = Effect::Position,
            _ => {}
        }
        if standalone_feedrate(line).is_some() {
            known.feed = true;
            traits.resets_feed = true;
        }
        if effect != Effect::None {
            known.pos = [false; 3];
            traits.moves = [true; 3];
            if effect == Effect::Everything || states_feed {
                known.feed = false;
                traits.resets_feed = true;
            }
        }
        if effect == Effect::Everything {
            known.e = false;
            known.flow = false;
            traits.resets_e = true;
        }
        self.lines.push(traits);
        self.states.push(SourceState {
            modes: line.state_after,
            known,
            e,
            feedrate,
            flow,
        });
    }
}

/// One motion span and the toolpath a rewrite of it may start from.
#[derive(Debug, Clone, PartialEq)]
pub struct GcodeRewriteSpan {
    pub span: GcodeMotionSpan,
    /// The span as the source itself establishes it. A coordinate that is unknown when the span
    /// starts is `None` until a move states it, and a feedrate is `0` until one is stated.
    pub toolpath: Toolpath,
    /// The span cannot be expressed in absolute coordinates, so its source lines are kept. Its
    /// toolpath is informative and must be handed back unchanged.
    pub verbatim: bool,
}

impl ImportedGcode {
    /// The motion spans, ready to be optimised and given to [`Self::emit_source_preserving_spans`].
    ///
    /// Use these rather than slices of [`Self::toolpath`]. The importer's running position ignores
    /// lines such as `G28`, so a slice can carry a start position that the machine is not at.
    pub fn rewrite_spans(&self) -> Vec<GcodeRewriteSpan> {
        let scales_flow = self.scales_flow();
        self.motion_spans()
            .into_iter()
            .map(|span| {
                let lines = span.first_source_line - 1..span.last_source_line;
                let verbatim = lines.clone().any(|line| {
                    let traits = self.context.lines[line];
                    traits.opaque
                        || (scales_flow && traits.states_e && !self.context.states[line].known.flow)
                });
                let mut segments = self.toolpath.segments[span.segment_range()].to_vec();
                if !verbatim {
                    for (segment, line) in segments.iter_mut().zip(lines) {
                        let states = &self.context.states;
                        keep_established(segment, states[line].known, states[line + 1].known);
                    }
                }
                GcodeRewriteSpan {
                    span,
                    toolpath: Toolpath {
                        version: self.toolpath.version,
                        meta: self.toolpath.meta.clone(),
                        segments,
                    },
                    verbatim,
                }
            })
            .collect()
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
        let span = rewrite.span;
        let lifted = &self.toolpath.segments[span.segment_range()];
        if given.segments == lifted || given.segments == rewrite.toolpath.segments {
            return Ok(&rewrite.toolpath.segments);
        }
        if rewrite.verbatim {
            return Err(GcodeImportError::new(
                span.first_source_line,
                format!(
                    "motion span {index} starts from a state the file does not establish, so it can \
                     only be kept as written, not replaced"
                ),
            ));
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
                    span.first_source_line,
                    format!(
                        "motion span {index} was altered on the assumption of a start position the \
                         file does not establish; start from ImportedGcode::rewrite_spans"
                    ),
                ));
            }
        }
        Ok(&given.segments)
    }

    /// Emit each span so that it reads nothing from, and leaves nothing behind for, the copied lines
    /// around it.
    ///
    /// Only g-code flavors can be spliced: the others render a whole document per call. The
    /// spindle/laser power channel is refused for a related reason. The importer does not lift
    /// `S`/`M3`/`M5`, so the beam state the copied lines leave is unknown and a span cannot restore it.
    pub(super) fn emit_normalized_span_lines(
        &self,
        span_toolpaths: &[Toolpath],
        params: &EmitParams,
    ) -> Result<Vec<Vec<String>>, GcodeImportError> {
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
                    "cannot splice {} emitted motion spans into {} imported motion spans",
                    span_toolpaths.len(),
                    rewrites.len()
                ),
            ));
        }
        let mut writer = SpanWriter {
            imported: self,
            // The RS-274 frame is emitted once per program, never per span, and a caller may hand us a
            // profile's `EmitParams` as they are.
            params: EmitParams {
                cnc_frame: None,
                ..params.clone()
            },
            scales_flow: self.scales_flow(),
            last_absolute_e: self
                .context
                .states
                .iter()
                .rposition(|state| state.modes.extrusion_mode == ExtrusionMode::Absolute),
            modal: ModalState::default(),
            motion: None,
            e_error: 0.0,
        };
        let mut next_line = 0;
        let mut out = Vec::with_capacity(rewrites.len());
        for (index, (rewrite, given)) in rewrites.iter().zip(span_toolpaths).enumerate() {
            for line in &self.context.lines[next_line..rewrite.span.first_source_line - 1] {
                writer.pass(*line);
            }
            next_line = rewrite.span.last_source_line;
            let segments = self.replacement(index, rewrite, given)?;
            out.push(if rewrite.verbatim {
                writer.copy(rewrite.span)?
            } else {
                writer.write(rewrite.span, segments)?
            });
        }
        Ok(out)
    }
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

/// Below this the extruder coordinate the span left differs from the source's only by the rounding of
/// the emitted words.
const E_WORD_RESOLUTION_MM: f64 = 1e-6;

struct SpanWriter<'a> {
    imported: &'a ImportedGcode,
    params: EmitParams,
    scales_flow: bool,
    last_absolute_e: Option<usize>,
    modal: ModalState,
    /// The motion command the controller was last left in by a written span.
    motion: Option<MotionMode>,
    /// Controller extruder coordinate minus the source's, at a span border.
    e_error: f64,
}

impl SpanWriter<'_> {
    /// Account for a copied line.
    fn pass(&mut self, line: LineTraits) {
        for (axis, moves) in line.moves.into_iter().enumerate() {
            if moves {
                self.modal.forget_axis(axis);
            }
        }
        if line.resets_feed {
            self.modal.forget_speed();
        }
        if line.resets_e {
            self.e_error = 0.0;
        }
    }

    /// Keep a span as it was written.
    fn copy(&mut self, span: GcodeMotionSpan) -> Result<Vec<String>, GcodeImportError> {
        let range = span.first_source_line - 1..span.last_source_line;
        let traits = &self.imported.context.lines[range.clone()];
        if !self.params.flavor.has_extruder() && traits.iter().any(|line| line.states_e) {
            return Err(GcodeImportError::new(
                span.first_source_line,
                format!(
                    "this extruding move starts from a state the file does not establish, so it can \
                     only be kept as written, and flavor {:?} has no extruder axis",
                    self.params.flavor
                ),
            ));
        }
        let mut lines = Vec::new();
        // `X10` on its own continues the source's motion command, not the last one written here.
        let source_motion = self.imported.context.states[range.start].modes.motion;
        if !traits[0].states_motion && self.motion.is_some() && self.motion != source_motion {
            lines.push(match source_motion {
                Some(MotionMode::Rapid) => "G0".to_string(),
                Some(MotionMode::Linear) => "G1".to_string(),
                _ => {
                    return Err(GcodeImportError::new(
                        span.first_source_line,
                        "this move continues an arc from a state the file does not establish",
                    ))
                }
            });
        }
        lines.extend(self.imported.source_lines[range].iter().cloned());
        self.pass(LineTraits {
            moves: [true; 3],
            resets_e: true,
            resets_feed: true,
            ..LineTraits::default()
        });
        self.motion = None;
        Ok(lines)
    }

    /// Write a span, and put the source's own state back after it.
    fn write(
        &mut self,
        span: GcodeMotionSpan,
        segments: &[Segment],
    ) -> Result<Vec<String>, GcodeImportError> {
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

        let has_extruder = self.params.flavor.has_extruder();
        let mut lines = modal_prologue(&self.params, self.scales_flow, self.modal.e_abs);
        let body = emit_span(segments, &self.params, &mut self.modal).map_err(|error| {
            GcodeImportError::new(0, format!("emit refused the rewrite: {error}"))
        })?;
        for line in &body {
            self.motion = match line.split(' ').next() {
                Some("G0") => Some(MotionMode::Rapid),
                Some("G1") => Some(MotionMode::Linear),
                Some("G2") => Some(MotionMode::ClockwiseArc),
                Some("G3") => Some(MotionMode::CounterClockwiseArc),
                _ => self.motion,
            };
        }
        if before.known.feed {
            lines.extend(body);
        } else {
            // A zero speed here means the file has not stated one, so the controller's own stands.
            lines.extend(body.iter().map(|line| {
                line.split(' ')
                    .filter(|word| *word != "F0")
                    .collect::<Vec<_>>()
                    .join(" ")
            }));
        }
        if self.modal.speed == Some(Feedrate::ZERO) {
            self.modal.forget_speed();
        }

        if has_extruder && after.known.e {
            self.e_error = if self.params.relative_e {
                let written: f64 = segments
                    .iter()
                    .map(|segment| (segment.filament.value() * 1e6).round() / 1e6)
                    .sum();
                self.e_error + written - (after.e - before.e)
            } else {
                self.modal.e_abs.value() - after.e
            };
            // Only absolute `E` reads the coordinate.
            let is_read = span.last_source_line < self.imported.source_lines.len()
                && self.last_absolute_e >= Some(span.last_source_line);
            if is_read && self.e_error.abs() > E_WORD_RESOLUTION_MM {
                lines.push(format!("G92 E{}", format_number(after.e)));
                self.e_error = 0.0;
            }
        }
        if has_extruder && self.scales_flow && after.flow != 1.0 {
            lines.push(format!("M221 S{}", format_number(after.flow * 100.0)));
        }
        let relative = after.modes.distance_mode == DistanceMode::Relative;
        if relative {
            lines.push("G91".to_string());
        }
        // After `G91`, because some firmware lets that switch the extruder too.
        let relative_e = after.modes.extrusion_mode == ExtrusionMode::Relative;
        if has_extruder && (relative || relative_e != self.params.relative_e) {
            lines.push(if relative_e { "M83" } else { "M82" }.to_string());
        }
        let inches = after.modes.units == UnitMode::Inches;
        if inches {
            lines.push("G20".to_string());
        }
        if let (Some(written), Some(source), true) =
            (self.modal.speed, after.feedrate, after.known.feed)
        {
            // Whether a controller converts its feedrate on `G20` is not something to rely on.
            if inches || written != Feedrate(source) {
                let feed = format_number(if inches { source / 25.4 } else { source });
                lines.push(match (has_extruder, after.modes.motion) {
                    (false, _) => format!("F{feed}"),
                    (true, Some(MotionMode::Rapid)) => {
                        self.motion = Some(MotionMode::Rapid);
                        format!("G0 F{feed}")
                    }
                    (true, _) => {
                        self.motion = Some(MotionMode::Linear);
                        format!("G1 F{feed}")
                    }
                });
                self.modal.forget_speed();
            }
        }
        Ok(lines)
    }
}

/// The modes a written span runs in.
///
/// `G21`/`G90` are universal; every other line here addresses a filament axis. CNC, laser and robot
/// controllers have none, and an unknown M-code aborts the program on LinuxCNC/Fanuc, so the extruder
/// modes are gated on the predicate the emitter uses to decide whether to write `E` at all.
fn modal_prologue(params: &EmitParams, reset_flow: bool, e_start: Length) -> Vec<String> {
    let mut lines = vec!["G21".to_string(), "G90".to_string()];
    if params.flavor.has_extruder() {
        lines.push(if params.relative_e { "M83" } else { "M82" }.to_string());
        if !params.relative_e {
            lines.push(format!("G92 E{}", format_number(e_start.value())));
        }
        if reset_flow {
            lines.push("M221 S100".to_string());
        }
    }
    lines
}
