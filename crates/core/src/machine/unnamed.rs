//! A file and its firmware, or all three if nobody named it: then a value is known if every firmware has it.

use super::event::Stop;
use super::state::{Field, Tool};
use super::Value::Unknown;
use super::{read, Firmware, Move, PerTool, State, Step, Value, FIRMWARES_DIFFER};

/// What the filament of a move is worked out from, and its feedrate.
const AMOUNT: [Field; 6] = [
    Field::Units,
    Field::Distance,
    Field::EMode,
    Field::E,
    Field::Flow,
    Field::Tool,
];
const RATE: [Field; 3] = [Field::Feedrate, Field::Speed, Field::FMode];
/// Behind the fields in [`State::differing`].
const STOPPED: usize = Field::Flow as usize + 1;

/// The printer that a file is read for.
pub struct Machine {
    each: Vec<(Firmware, State)>,
    /// What is known whichever of them it is.
    state: State,
}

impl Machine {
    /// At the start of a job. `None`: nobody named the firmware.
    pub fn start(firmware: Option<Firmware>) -> Self {
        let named = firmware.as_slice();
        let of = if named.is_empty() {
            &Firmware::ALL
        } else {
            named
        };
        let each: Vec<_> = of.iter().map(|one| (*one, State::start(*one))).collect();
        let state = together(&each);
        Machine { each, state }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Reads a line. The second value: a difference between the firmwares begins here, so the line is one to report. That is
    ///
    /// - a field, or whether the print goes on, that did not differ before;
    /// - a move that not all make, unless the print has ended on one of them;
    /// - a filament or a feedrate of a move that all make, though all that it is worked out from did not differ.
    ///
    /// What differs from the start is on no line.
    pub fn line(&mut self, text: &str) -> (Step, bool) {
        let steps: Vec<_> = (self.each.iter_mut())
            .map(|(firmware, state)| state.step(&read(text, *firmware)))
            .collect();
        let before = std::mem::replace(&mut self.state, together(&self.each));
        let count = steps.iter().map(|step| step.moves.len()).max().unwrap_or(0);
        let same = steps.iter().all(|step| step.moves.len() == count);
        let moves: Vec<_> = (0..count)
            .filter_map(|n| {
                let each: Vec<_> = steps.iter().map(|step| step.moves.get(n)).collect();
                one_move(&each)
            })
            .collect();
        let (now, before) = (self.state.differing(), before.differing());
        let agreed = |from: &[Field]| !from.iter().any(|field| before[*field as usize]);
        let (amount, rate) = (agreed(&AMOUNT), agreed(&RATE));
        let begins =
            |one: &Move| amount && differs(&one.filament) || rate && differs(&one.feedrate);
        let differs = !same && !before[STOPPED]
            || now.iter().zip(&before).any(|(now, before)| *now && !before)
            || same && moves.iter().any(begins);
        // Which firmware refused a word is of no use where nobody knows the firmware.
        let refused = match steps.as_slice() {
            [step] => step.refused.clone(),
            _ => Vec::new(),
        };
        let step = Step {
            moves,
            refused,
            ..Step::default()
        };
        (step, differs)
    }
}

/// The value that all have. Where nobody knows it, it is unknown for the reason of the first.
fn agreed<T: PartialEq + Clone>(values: impl IntoIterator<Item = Value<T>>) -> Value<T> {
    let mut values = values.into_iter();
    let first = values.next().unwrap_or(Unknown(FIRMWARES_DIFFER));
    let same = |other: Value<T>| other == first || !(other.is_known() || first.is_known());
    if values.all(same) {
        first
    } else {
        Unknown(FIRMWARES_DIFFER)
    }
}

fn together(each: &[(Firmware, State)]) -> State {
    let mut state = each[0].1.clone();
    if each.len() == 1 {
        return state;
    }
    for (n, number) in state.numbers.iter_mut().enumerate() {
        *number = agreed(each.iter().map(|(_, one)| one.numbers[n]));
    }
    state.distance = agreed(each.iter().map(|(_, one)| one.distance));
    state.e_mode = agreed(each.iter().map(|(_, one)| one.e_mode));
    state.f_mode = agreed(each.iter().map(|(_, one)| one.f_mode));
    state.plane = agreed(each.iter().map(|(_, one)| one.plane));
    state.tool = agreed(each.iter().map(|(_, one)| one.tool));
    state.stopped = agreed(each.iter().map(|(_, one)| one.stopped));
    state.nozzle = of_each_tool(each, |one| &one.nozzle);
    state.flow = of_each_tool(each, |one| &one.flow);
    if !state.tool.is_known() {
        // The number of the active tool is not agreed, but its values may be.
        state.nozzle.active = Some(agreed(each.iter().map(|(_, one)| one.nozzle.of(one.tool))));
        let flow = |(firmware, one): &(Firmware, State)| one.flow_of_tool(firmware.rules());
        state.flow.active = Some(agreed(each.iter().map(flow)));
    }
    state
}

fn of_each_tool(each: &[(Firmware, State)], field: impl Fn(&State) -> &PerTool) -> PerTool {
    let mut all = PerTool::all(agreed(each.iter().map(|(_, one)| field(one).every)));
    for (tool, _) in each.iter().flat_map(|(_, one)| &field(one).tools) {
        all.set(
            *tool,
            agreed(each.iter().map(|(_, one)| field(one).get(*tool))),
        );
    }
    all
}

/// The move that every firmware makes. If one does not make it, all of it differs.
fn one_move(moves: &[Option<&Move>]) -> Option<Move> {
    let there: Vec<_> = moves.iter().flatten().copied().collect();
    let first = there.first()?;
    if there.len() < moves.len() || there.iter().any(|one| one.kind != first.kind) {
        return Some(Move::unknown(first.kind, FIRMWARES_DIFFER));
    }
    let axis = |of: fn(&Move) -> [Value<f64>; 3]| {
        [0, 1, 2].map(|axis| agreed(there.iter().map(|one| of(one)[axis])))
    };
    Some(Move {
        kind: first.kind,
        start: axis(|one| one.start),
        end: axis(|one| one.end),
        filament: agreed(there.iter().map(|one| one.filament)),
        feedrate: agreed(there.iter().map(|one| one.feedrate)),
        tool: agreed(there.iter().map(|one| one.tool)),
        temperature: agreed(there.iter().map(|one| one.temperature)),
        turn: first
            .turn
            .filter(|turn| there.iter().all(|one| one.turn == Some(*turn))),
    })
}

fn differs<T: PartialEq>(value: &Value<T>) -> bool {
    *value == Unknown(FIRMWARES_DIFFER)
}

impl PerTool {
    fn differs(&self) -> bool {
        let tools = self.tools.iter().map(|(_, value)| value);
        let mut all = tools.chain([&self.every]).chain(&self.active);
        all.any(differs)
    }
}

impl State {
    /// Whether the firmwares differ in each [`Field`], and last in whether the print goes on.
    fn differing(&self) -> Vec<bool> {
        let numbers = self.numbers.iter().map(differs);
        let others = [
            differs(&self.distance),
            differs(&self.e_mode),
            differs(&self.f_mode),
            differs(&self.plane),
            differs::<Tool>(&self.tool),
            self.nozzle.differs(),
            self.flow.differs(),
            differs::<Option<Stop>>(&self.stopped),
        ];
        numbers.chain(others).collect()
    }
}
