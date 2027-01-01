//! The state and how an event moves it.

use super::cell::{Operand, Operator, Rules};
use super::event::{
    Amount, Command, Event, Fault, Guarded, Line, Motion, Question, Stop, Turn, Whose,
};
use super::table::{EVERYTHING, START};
use super::Value::{Known, Unknown};
use super::{Firmware, Reason, Value};

/// The fields of the state, `ST-*` in docs/system.md. The first [`NUMBERS`] hold one number each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// ST-01, in the file's coordinates.
    X,
    Y,
    Z,
    /// ST-02: the machine's position minus the file's.
    Ox,
    Oy,
    Oz,
    /// ST-02: the part of it that homing keeps.
    Hx,
    Hy,
    Hz,
    /// ST-03: the mm that a number stands for.
    Units,
    /// ST-06
    E,
    /// ST-07, without the speed factor.
    Feedrate,
    /// ST-11
    Bed,
    /// ST-12
    Fan,
    /// ST-14
    Speed,
    /// ST-16: filament withdrawn and not given back.
    Retracted,
    /// ST-04
    Distance,
    /// ST-05: the flag of `M82` and `M83`. On Klipper `Distance` counts for `E` too.
    EMode,
    /// ST-07: what `F` is.
    FMode,
    /// ST-09
    Plane,
    /// ST-15
    Tool,
    /// ST-10
    Nozzle,
    /// ST-13
    Flow,
}

pub const NUMBERS: usize = Field::Retracted as usize + 1;
const OFFSET: usize = Field::Ox as usize;
const KEPT: usize = Field::Hx as usize;
/// More tools than a file can mean: Klipper reads 99 extruders from `printer.cfg`, RepRapFirmware has 50 tools.
pub(super) const TOOLS: usize = 99;
const TOO_MANY_TOOLS: Reason = "the file names more tools than a printer can have";
/// Nobody can say whether a line below `if` or `while` runs.
const IN_BLOCK: Reason = "nobody can say whether a line below `if` or `while` runs";
const LENGTH: Reason = "the length is configured in the firmware";
const RATE: Reason = "the speed is configured in the firmware";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distance {
    Absolute,
    Relative,
}

/// What `F` is: mm/min, or after `G93` a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    Rate,
    Time,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plane {
    Xy,
    Xz,
    Yz,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Units(f64),
    Distance(Distance),
    Extrusion(Distance),
    Feed(Feed),
    Plane(Plane),
}

/// The active tool. A number, because a word may give a fraction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tool {
    None,
    Number(f64),
}

/// A value of each tool.
#[derive(Debug, Clone, PartialEq)]
pub struct PerTool {
    /// Of every tool that is not named below.
    pub every: Value<f64>,
    /// Of the active tool while its number is not known.
    pub active: Option<Value<f64>>,
    /// By number, sorted.
    pub tools: Vec<(f64, Value<f64>)>,
}

impl PerTool {
    pub const fn all(every: Value<f64>) -> Self {
        PerTool {
            every,
            active: None,
            tools: Vec::new(),
        }
    }

    pub fn get(&self, tool: f64) -> Value<f64> {
        self.at(tool).map_or(self.every, |at| self.tools[at].1)
    }

    /// Where a tool is, or where it would be.
    fn at(&self, tool: f64) -> Result<usize, usize> {
        let tool = tool + 0.0; // -0 is tool 0
        (self.tools).binary_search_by(|(number, _)| number.total_cmp(&tool))
    }

    pub(super) fn set(&mut self, tool: f64, value: Value<f64>) {
        match self.at(tool) {
            Ok(at) => self.tools[at].1 = value,
            Err(at) => self.tools.insert(at, (tool + 0.0, value)),
        }
    }

    /// A line costs as much as there are tools, so a file cannot name as many as it likes.
    fn limit(&mut self) {
        if self.tools.len() > TOOLS {
            *self = PerTool::all(Unknown(TOO_MANY_TOOLS));
        }
    }

    /// Of the active tool.
    pub fn of(&self, tool: Value<Tool>) -> Value<f64> {
        match tool {
            Known(Tool::Number(number)) => self.get(number),
            Known(Tool::None) => self.every,
            Unknown(reason) => self.active.unwrap_or(Unknown(reason)),
        }
    }
}

/// The state of a printer between two lines.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// By [`Field`].
    pub numbers: [Value<f64>; NUMBERS],
    pub distance: Value<Distance>,
    pub e_mode: Value<Distance>,
    pub f_mode: Value<Feed>,
    pub plane: Value<Plane>,
    pub tool: Value<Tool>,
    pub nozzle: PerTool,
    pub flow: PerTool,
    /// The indentation of an `if` or `while`: the lines indented more may not run.
    pub block: Option<usize>,
    /// Why the firmware has ended the print.
    pub stopped: Value<Option<Stop>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Line,
    Arc,
}

/// A move of the head or the filament, in the machine's coordinates, mm and mm/min, with the factors in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub kind: Kind,
    pub start: [Value<f64>; 3],
    pub end: [Value<f64>; 3],
    pub filament: Value<f64>,
    pub feedrate: Value<f64>,
    pub tool: Value<Tool>,
    pub temperature: Value<f64>,
    /// Of an arc.
    pub turn: Option<Turn>,
}

impl Move {
    /// A move of which nothing is known.
    pub fn unknown(kind: Kind, reason: Reason) -> Self {
        Move {
            kind,
            start: [Unknown(reason); 3],
            end: [Unknown(reason); 3],
            filament: Unknown(reason),
            feedrate: Unknown(reason),
            tool: Unknown(reason),
            temperature: Unknown(reason),
            turn: None,
        }
    }
}

/// What a line did besides moving the state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Step {
    pub moves: Vec<Move>,
    /// The words for which the firmware refused a command.
    pub refused: Vec<&'static str>,
    /// What the line leaves unknown whatever its other commands do.
    pub(super) lost: Vec<(&'static [Field], Reason)>,
}

fn sum(a: Value<f64>, b: Value<f64>) -> Value<f64> {
    a.and_then(|a| b.map(|b| a + b))
}

fn difference(a: Value<f64>, b: Value<f64>) -> Value<f64> {
    a.and_then(|a| b.map(|b| a - b))
}

fn product(a: Value<f64>, b: Value<f64>) -> Value<f64> {
    a.and_then(|a| b.map(|b| a * b))
}

/// Where a coordinate stands after a word: for an absolute one the old place does not matter.
fn moved(relative: Value<bool>, value: Value<f64>, at: Value<f64>) -> Value<f64> {
    match relative {
        Known(false) => value,
        Known(true) => value.and_then(|value| at.map(|at| at + value)),
        Unknown(reason) => Unknown(reason),
    }
}

fn is<T: PartialEq>(value: Value<T>, wanted: T) -> Value<bool> {
    value.map(|value| value == wanted)
}

/// Either value holds: if they differ, nobody knows which.
fn either<T: PartialEq>(mine: &mut Value<T>, other: Value<T>, reason: Reason) {
    if *mine != other {
        *mine = Unknown(reason);
    }
}

fn unknown<T>(value: &mut Value<T>, reason: Reason) {
    if value.is_known() {
        *value = Unknown(reason); // the first reason stays
    }
}

impl State {
    /// At the start of a job, for a file whose printer nobody asked: what was never stated is unknown.
    pub fn start(firmware: Firmware) -> Self {
        let [klipper, marlin, rrf] = START;
        match firmware {
            Firmware::Klipper => klipper,
            Firmware::Marlin => marlin,
            Firmware::RepRapFirmware => rrf,
        }
    }

    pub fn number(&self, field: Field) -> Value<f64> {
        self.numbers[field as usize]
    }

    /// Moves the state over a line that [`super::read()`] read for the same firmware.
    pub fn step(&mut self, line: &Line) -> Step {
        let (before, mut step) = (self.clone(), Step::default());
        if line.indentation.is_some_and(|by| Some(by) <= self.block) {
            self.block = None;
        }
        let within = self.block.is_some();
        if self.stopped == Known(None) {
            let rules = line.firmware.rules();
            for command in &line.commands {
                match self.obey(command, rules, &mut step) {
                    Ok(()) => {}
                    Err(Fault::Refused(word)) => step.refused.push(word),
                    Err(Fault::Stops(_)) if within => {
                        self.forget(EVERYTHING, IN_BLOCK);
                        break;
                    }
                    Err(Fault::Stops(stop)) => {
                        self.stopped = Known(Some(stop));
                        break;
                    }
                }
                if command.opens_block && self.block.is_none() {
                    self.block = line.indentation;
                }
            }
        }
        let mut places = [None; 3];
        for (fields, reason) in std::mem::take(&mut step.lost) {
            self.forget(fields, reason);
            for field in fields.iter().filter(|field| (**field as usize) < 3) {
                places[*field as usize] = Some(reason);
            }
        }
        lose(places, step.moves.iter_mut());
        if within {
            step.perhaps(0, IN_BLOCK);
            self.join(&before, IN_BLOCK);
        }
        step
    }

    fn obey(&mut self, command: &Command, rules: &Rules, step: &mut Step) -> Result<(), Fault> {
        let besides = command.besides.iter();
        let besides: Vec<_> = besides
            .filter(|one| self.answer(&one.when) != Known(false))
            .collect();
        if self.run(&command.events, rules, step)? {
            for one in besides {
                self.apply(&one.event, rules, step)?;
            }
        }
        Ok(())
    }

    /// Whether every question is answered with yes.
    fn answer(&self, questions: &[Question]) -> Value<bool> {
        let mut all = Known(true);
        for question in questions {
            match self.answer_one(question) {
                Known(true) => {}
                Known(false) => return Known(false),
                Unknown(reason) => all = all.and_then(|_| Unknown(reason)),
            }
        }
        all
    }

    fn answer_one(&self, question: &Question) -> Value<bool> {
        match *question {
            Question::Open(reason) => Unknown(reason),
            Question::Distance(distance) => is(self.distance, distance),
            Question::Feed(feed) => is(self.f_mode, feed),
            Question::NoTool => is(self.tool, Tool::None),
            Question::ToolChanges(None) => self.tool.map(|_| true),
            Question::ToolChanges(Some(new)) => {
                new.and_then(|new| self.tool.map(|old| old != Tool::Number(new)))
            }
            Question::NoCentre(of) => match self.plane {
                Known(plane) => Known(of[plane as usize]),
                Unknown(reason) if of != [of[0]; 3] => Unknown(reason),
                Unknown(_) => Known(of[0]),
            },
        }
    }

    /// Runs the events of a command; false if the rest of it was ignored.
    fn run(&mut self, events: &[Guarded], rules: &Rules, step: &mut Step) -> Result<bool, Fault> {
        for (n, one) in events.iter().enumerate() {
            let reason = match self.answer(&one.when) {
                Known(false) => continue,
                Known(true) => {
                    match one.event {
                        Event::Ignore => return Ok(false),
                        Event::Stop(statement) => return Err(Fault::Stops(Stop::Told(statement))),
                        _ => self.apply(&one.event, rules, step)?,
                    }
                    continue;
                }
                Unknown(reason) => reason,
            };
            // Nobody can say: what is the same with and without the event is known.
            let (before, moves) = (self.clone(), step.moves.len());
            let mut stops = matches!(one.event, Event::Stop(_));
            if !stops && one.event != Event::Ignore {
                self.apply(&one.event, rules, step)?;
                step.perhaps(moves, reason);
                self.join(&before, reason);
                continue;
            }
            match self.run(&events[n + 1..], rules, step) {
                Err(Fault::Stops(stop)) if stops => return Err(Fault::Stops(stop)), // either way
                Err(Fault::Stops(_)) => stops = true,
                Ok(_) | Err(Fault::Refused(_)) => {}
            }
            step.perhaps(moves, reason);
            if stops {
                self.forget(EVERYTHING, reason);
            } else {
                self.join(&before, reason);
            }
            return Ok(true);
        }
        Ok(true)
    }

    fn apply(&mut self, event: &Event, rules: &Rules, step: &mut Step) -> Result<(), Fault> {
        match *event {
            Event::Move(ref motion) => return self.go(motion, rules, step),
            Event::Home(axes) => {
                for axis in (0..3).filter(|axis| axes[*axis]) {
                    self.numbers[axis] = Unknown("homing");
                    self.numbers[OFFSET + axis] = self.numbers[KEPT + axis];
                }
            }
            Event::SetPosition(axis, to) => {
                let to = self.amount(to);
                self.numbers[OFFSET + axis] = difference(self.machine(axis), to);
                self.numbers[axis] = to;
            }
            Event::SetOffset(axis, to) => {
                let to = self.amount(to);
                self.shift(axis, to);
            }
            Event::ShiftOffset(axis, by) => {
                let to = sum(self.numbers[KEPT + axis], self.amount(by));
                self.shift(axis, to);
            }
            Event::SetE(to) => self.set(Field::E, to),
            Event::SetFeedrate(to) => self.set(Field::Feedrate, to),
            Event::SetBed(to) => self.set(Field::Bed, to),
            Event::SetFan(to) => self.set(Field::Fan, to),
            Event::SetSpeed(to) => self.set(Field::Speed, to),
            Event::SetMode(mode) => match mode {
                Mode::Units(mm) => self.numbers[Field::Units as usize] = Known(mm),
                Mode::Distance(distance) => self.distance = Known(distance),
                Mode::Extrusion(distance) => self.e_mode = Known(distance),
                Mode::Feed(feed) => self.f_mode = Known(feed),
                Mode::Plane(plane) => self.plane = Known(plane),
            },
            Event::SetNozzle(whose, to) => {
                let to = self.amount(to);
                set_of(&mut self.nozzle, self.tool, whose, to);
            }
            Event::SetFlow(whose, to) => {
                let to = self.amount(to);
                if rules.flow_per_tool {
                    set_of(&mut self.flow, self.tool, whose, to);
                } else {
                    self.flow = PerTool::all(to);
                }
            }
            Event::SelectTool(tool) => {
                let tool = tool.map_or(Known(Tool::None), |tool| tool.map(Tool::Number));
                if tool != self.tool {
                    self.nozzle.active = None;
                    self.flow.active = None;
                }
                self.tool = tool;
            }
            Event::Retract => {
                self.numbers[Field::Retracted as usize] = Unknown(LENGTH);
                let at = self.place();
                self.record((Kind::Line, None), at, Unknown(LENGTH), Unknown(RATE), step);
            }
            Event::Opaque(fields, reason) => self.forget(fields, reason),
            Event::OpaqueLine(fields, reason) => {
                step.lost.push((fields, reason));
                self.forget(fields, reason);
            }
            Event::Fault(ref fault) => return Err(fault.clone()),
            // Only `run` knows what is left of the command.
            Event::Ignore | Event::Stop(_) => {}
        }
        Ok(())
    }

    fn set(&mut self, field: Field, to: Amount) {
        self.numbers[field as usize] = self.amount(to);
    }

    fn amount(&self, amount: Amount) -> Value<f64> {
        amount
            .then
            .iter()
            .fold(amount.value, |value, (operator, operand)| {
                let by = match *operand {
                    Operand::Number(number) => Known(number),
                    Operand::Of(field) => self.number(field),
                };
                operator.of(value, by)
            })
    }

    /// The offset that homing keeps gets another value, the machine stays.
    fn shift(&mut self, axis: usize, to: Value<f64>) {
        let change = difference(to, self.numbers[KEPT + axis]);
        self.numbers[KEPT + axis] = to;
        self.numbers[OFFSET + axis] = sum(self.numbers[OFFSET + axis], change);
        self.numbers[axis] = difference(self.numbers[axis], change);
    }

    /// Where the machine stands on an axis.
    fn machine(&self, axis: usize) -> Value<f64> {
        sum(self.numbers[axis], self.numbers[OFFSET + axis])
    }

    fn place(&self) -> [Value<f64>; 3] {
        [0, 1, 2].map(|axis| self.machine(axis))
    }

    fn go(&mut self, motion: &Motion, rules: &Rules, step: &mut Step) -> Result<(), Fault> {
        let start = self.place();
        let units = self.number(Field::Units);
        let relative = is(self.distance, Distance::Relative);
        for (axis, value) in motion.axes.iter().enumerate() {
            if let Some(value) = value {
                self.numbers[axis] = moved(relative, product(*value, units), self.numbers[axis]);
            }
        }
        if let Some(fault) = &motion.fault {
            return Err(fault.clone());
        }
        let mut filament = Known(0.0);
        let without_tool = rules.no_tool_no_filament && self.tool == Known(Tool::None);
        if let (Some(value), false) = (motion.e, without_tool) {
            let (value, e) = (product(value, units), self.number(Field::E));
            let flag = is(self.e_mode, Distance::Relative);
            let distance = match rules.distance_governs_e {
                true => relative,
                false => Known(false),
            };
            let relative = match (flag, distance) {
                (Known(true), _) | (_, Known(true)) => Known(true),
                (Known(false), _) => distance,
                (Unknown(_), _) => flag,
            };
            filament = match relative {
                Known(true) => value,
                Known(false) => difference(value, e),
                Unknown(reason) => Unknown(reason),
            };
            if relative != Known(true) || rules.relative_e_counts {
                self.numbers[Field::E as usize] = moved(relative, value, e);
            }
        }
        let mut feedrate = self.number(Field::Feedrate);
        let named = motion.axes.iter().any(Option::is_some);
        if named || rules.every_move_scaled {
            if filament != Known(0.0) {
                filament = product(filament, self.flow_of_tool(rules));
            }
            feedrate = product(feedrate, self.number(Field::Speed));
        }
        feedrate = self.f_mode.and_then(|mode| {
            feedrate.and_then(|rate| match mode {
                Feed::Rate => Known(rate),
                Feed::Time => Unknown("F is a time after G93"),
            })
        });
        let goes = named && (start != self.place() || !start.iter().all(Value::is_known));
        if goes || filament != Known(0.0) || motion.kind == Kind::Arc {
            let to_centre = |value| match self.plane {
                Known(Plane::Xy) => product(value, units),
                Known(_) => Unknown("the arc is not in the plane XY"),
                Unknown(reason) => Unknown(reason),
            };
            let turn = motion.turn.map(|turn| Turn {
                to_centre: turn.to_centre.map(to_centre),
                ..turn
            });
            self.record((motion.kind, turn), start, filament, feedrate, step);
        }
        let left = difference(self.number(Field::Retracted), filament);
        self.numbers[Field::Retracted as usize] = left.map(|left| left.max(0.0));
        Ok(())
    }

    pub(super) fn flow_of_tool(&self, rules: &Rules) -> Value<f64> {
        match rules.flow_per_tool {
            true => self.flow.of(self.tool),
            false => self.flow.every,
        }
    }

    fn record(
        &self,
        (kind, turn): (Kind, Option<Turn>),
        start: [Value<f64>; 3],
        filament: Value<f64>,
        feedrate: Value<f64>,
        step: &mut Step,
    ) {
        step.moves.push(Move {
            kind,
            start,
            end: self.place(),
            filament,
            feedrate,
            tool: self.tool,
            temperature: self.nozzle.of(self.tool),
            turn,
        });
    }

    fn forget(&mut self, fields: &[Field], reason: Reason) {
        for field in fields {
            match field {
                Field::Distance => unknown(&mut self.distance, reason),
                Field::EMode => unknown(&mut self.e_mode, reason),
                Field::FMode => unknown(&mut self.f_mode, reason),
                Field::Plane => unknown(&mut self.plane, reason),
                Field::Tool => unknown(&mut self.tool, reason),
                Field::Nozzle => self.nozzle = PerTool::all(Unknown(reason)),
                Field::Flow => self.flow = PerTool::all(Unknown(reason)),
                number => unknown(&mut self.numbers[*number as usize], reason),
            }
        }
    }

    /// Either this state or the other holds.
    fn join(&mut self, other: &State, reason: Reason) {
        for (mine, other) in self.numbers.iter_mut().zip(other.numbers) {
            either(mine, other, reason);
        }
        either(&mut self.distance, other.distance, reason);
        either(&mut self.e_mode, other.e_mode, reason);
        either(&mut self.f_mode, other.f_mode, reason);
        either(&mut self.plane, other.plane, reason);
        either(&mut self.tool, other.tool, reason);
        for (mine, other) in [
            (&mut self.nozzle, &other.nozzle),
            (&mut self.flow, &other.flow),
        ] {
            if mine == other {
                continue;
            }
            for (tool, _) in &other.tools {
                mine.set(*tool, mine.get(*tool));
            }
            for (tool, value) in &mut mine.tools {
                either(value, other.get(*tool), reason);
            }
            either(&mut mine.every, other.every, reason);
            mine.active = None;
            mine.limit();
        }
    }
}

/// The moves of a line after which nobody knows these axes. In one pass, for a line may have as many moves as it is long.
fn lose<'a>(places: [Option<Reason>; 3], moves: impl Iterator<Item = &'a mut Move>) {
    for one in moves {
        for (axis, reason) in places.iter().enumerate() {
            if let Some(reason) = reason {
                one.start[axis] = Unknown(reason);
                one.end[axis] = Unknown(reason);
            }
        }
    }
}

fn set_of(values: &mut PerTool, active: Value<Tool>, whose: Whose, to: Value<f64>) {
    let of_active = matches!(whose, Whose::Active(_));
    let tool = match (whose, active) {
        (Whose::Every, _) => return *values = PerTool::all(to),
        (Whose::Tool(tool), _) => tool,
        (Whose::Active(_), Known(Tool::Number(tool))) => Known(tool),
        (Whose::Active(Some(tool)), Known(Tool::None)) => Known(tool),
        (Whose::Active(None), Known(Tool::None)) => return, // no tool, nothing to set
        (Whose::Active(_), Unknown(reason)) => Unknown(reason),
    };
    match tool {
        Known(tool) => {
            values.set(tool, to);
            if !active.is_known() {
                values.active = None; // it may be this one
            }
            values.limit();
        }
        Unknown(reason) => {
            *values = PerTool::all(Unknown(reason));
            values.active = of_active.then_some(to); // `T{a}` may name another one
        }
    }
}

impl Operator {
    pub(super) fn of(self, a: Value<f64>, b: Value<f64>) -> Value<f64> {
        match self {
            Operator::Times => product(a, b),
            Operator::Over => a.and_then(|a| b.map(|b| a / b)),
            Operator::Minus => difference(a, b),
        }
    }
}

impl Step {
    /// The moves from this one on may not have happened.
    fn perhaps(&mut self, from: usize, reason: Reason) {
        for one in &mut self.moves[from..] {
            *one = Move::unknown(one.kind, reason);
        }
    }
}
