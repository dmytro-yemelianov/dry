//! What a line tells the printer. An event holds the numbers of the line; what depends on the state (units, modes, the
//! active tool) is left to [`super::State::step`].

use super::cell::{Operand, Operator};
use super::state::{Distance, Feed, Field, Kind, Mode};
use super::{Firmware, Reason, Value};
use std::fmt;

/// A line as one firmware reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub firmware: Firmware,
    /// The spaces before it; `None` if there is nothing but a comment.
    pub indentation: Option<usize>,
    pub commands: Vec<Command>,
}

/// One command: its events in order. One that is refused or ignored ends the command and not the line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Command {
    /// As the table has it: `M109`. Empty if the line ends before there is one.
    pub name: String,
    pub events: Vec<Guarded>,
    /// What may happen besides, if the events were not cut short. The questions are about the state before them.
    pub besides: Vec<Guarded>,
    /// The lines indented below this one may not run.
    pub opens_block: bool,
}

/// An event that happens if the state answers every question with yes.
#[derive(Debug, Clone, PartialEq)]
pub struct Guarded {
    pub when: Vec<Question>,
    pub event: Event,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Question {
    /// Nobody can answer it: a word is an expression.
    Open(Reason),
    Distance(Distance),
    Feed(Feed),
    NoTool,
    /// Whether another tool than this is active.
    ToolChanges(Option<Value<f64>>),
    /// Whether the arc has no centre in the plane XY, XZ or YZ.
    NoCentre([bool; 3]),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Move(Motion),
    Home([bool; 3]),
    /// The place where the machine stands gets another number on this axis.
    SetPosition(usize, Amount),
    /// The same, by the offset that homing keeps.
    SetOffset(usize, Amount),
    ShiftOffset(usize, Amount),
    SetE(Amount),
    SetMode(Mode),
    SetFeedrate(Amount),
    SetNozzle(Whose, Amount),
    SetBed(Amount),
    SetFan(Amount),
    SetFlow(Whose, Amount),
    SetSpeed(Amount),
    SelectTool(Option<Value<f64>>),
    /// Firmware retraction, or its end: how far and how fast stands in the configuration.
    Retract,
    /// These fields are unknown from here on.
    Opaque(&'static [Field], Reason),
    /// The same, also after the other commands of the line, and its moves have no known place.
    OpaqueLine(&'static [Field], Reason),
    /// The rest of the command does not count.
    Ignore,
    /// The print ends here.
    Stop(&'static str),
    /// The command cannot be read any further.
    Fault(Fault),
}

/// The words of a move as they stand in the line, up to the first that the firmware cannot read.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    pub kind: Kind,
    pub axes: [Option<Value<f64>>; 3],
    pub e: Option<Value<f64>>,
    /// Of an arc.
    pub turn: Option<Turn>,
    pub fault: Option<Fault>,
}

/// How an arc gets from its start to its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub clockwise: bool,
    /// From the start to the centre along X and Y: of a [`Motion`] as `I` and `J` stand in the line, of a
    /// [`super::Move`] in mm, and unknown unless the arc is in the plane XY.
    pub to_centre: [Value<f64>; 2],
}

/// A number of the line and what the state still does to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Amount {
    pub value: Value<f64>,
    pub then: &'static [(Operator, Operand)],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Whose {
    Every,
    Tool(Value<f64>),
    /// The active tool, or this one if none is.
    Active(Option<f64>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// The firmware reports an error, does no more of the command and goes on.
    Refused(&'static str),
    Stops(Stop),
}

/// Why the firmware ends the print. The state keeps it, so it holds nothing of the line, which may be of any length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stop {
    /// By this statement of the table.
    Told(&'static str),
    NoNumber(&'static str),
    NoWholeNumber(&'static str),
    NoExtruder,
    Malformed,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stop::Told(statement) => f.write_str(statement),
            Stop::NoNumber(word) => write!(f, "no number behind {word}"),
            Stop::NoWholeNumber(word) => write!(f, "no whole number behind {word}"),
            Stop::NoExtruder => f.write_str("no extruder of this name"),
            Stop::Malformed => f.write_str("malformed command"),
        }
    }
}
