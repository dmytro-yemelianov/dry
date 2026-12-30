//! The notation of the effects table as types: what `table.rs` is written in. `README.md` of the machine model says what
//! each means; a condition or value here is about the words of a command and is settled by [`super::read()`].

use super::state::{Distance, Feed, Field, Kind, Mode};
use super::Reason;

/// How a firmware reads a line and makes a move: the `[[rule]]` entries.
pub struct Rules {
    pub quotes_hide: bool,
    pub either_case: bool,
    pub checksum: Checksum,
    pub line_number: LineNumber,
    pub every_command: bool,
    pub names: Names,
    pub subcode_counts: bool,
    pub first_counts: bool,
    pub whole_number: bool,
    pub exponents: bool,
    pub no_number: NoNumber,
    pub no_number_in_move: NoNumber,
    pub moves: &'static [&'static str],
    pub text_commands: &'static [&'static str],
    /// Characters of a line that are read; 0 is all.
    pub length: usize,
    pub control_flow: &'static [&'static str],
    pub distance_governs_e: bool,
    pub relative_e_counts: bool,
    pub every_move_scaled: bool,
    pub flow_per_tool: bool,
    pub no_tool_no_filament: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Checksum {
    Word,
    Cut,
    Verify,
}

#[derive(Clone, Copy, PartialEq)]
pub enum LineNumber {
    ToTheNextLetter,
    Number,
    Digits,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Names {
    Text,
    Spaced,
    Signed,
}

#[derive(Clone, Copy, PartialEq)]
pub enum NoNumber {
    Stops,
    Absent,
    Refused,
}

/// What a name stands for in the table.
#[derive(Clone, Copy)]
pub enum Entry {
    Row(usize),
    /// Without effect on the firmwares that have it.
    Neutral([bool; 3]),
}

pub type Row = [Option<Cell>; 3];
type Tests = &'static [Test];

pub struct Cell {
    /// Words that must be whole numbers, or the print ends.
    pub whole: &'static [&'static str],
    /// What a macro, an option of the build or the configuration may change besides.
    pub may: &'static [(Tests, &'static [Field], Reason)],
    pub run: &'static [(Tests, Do)],
}

/// A condition. The last three are about the state, so the event asks them.
pub enum Test {
    NoWords,
    Axis(bool),
    Letter(&'static str, bool),
    Word(&'static str, bool),
    Text(&'static str, &'static str),
    Number(&'static str, Compare, f64),
    NoCentre,
    ToolChanges,
    NoTool,
    Distance(Distance),
    Feed(Feed),
}

pub enum Compare {
    Is,
    IsNot,
    Below,
    AtMost,
    Above,
    AtLeast,
}

pub enum Do {
    Move(Kind),
    Home,
    Retract,
    Ignore,
    Stop(&'static str),
    Forget(&'static [Field], Reason),
    Lose(&'static [Field], Reason),
    Place(usize, Terms),
    ShiftTo(usize, Terms),
    ShiftBy(usize, Terms),
    Mode(Mode),
    Tool(Terms),
    NoTool,
    E(Terms),
    Feedrate(Terms),
    Bed(Terms),
    Fan(Terms),
    Speed(Terms),
    Nozzle(Tools, Terms),
    Flow(Tools, Terms),
}

/// A value: the first of these whose word is there.
pub type Terms = &'static [Term];

pub struct Term {
    pub of: Source,
    pub then: &'static [(Operator, Operand)],
}

pub enum Source {
    Number(f64),
    Word(Function, &'static str),
    ToolIndex(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Operator {
    Times,
    Over,
    Minus,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Operand {
    Number(f64),
    Of(Field),
}

pub enum Function {
    Same,
    Int,
    Byte,
    ShareOf255,
    IntShareOf255,
    ShareOr255,
}

/// Whose value: that of the tool that is named, else of the active one, else of this one.
pub enum Tools {
    Every,
    One {
        named: Option<Source>,
        active: bool,
        otherwise: Option<f64>,
    },
}
