//! What a line says to one firmware: which commands run, which words count, and what the table makes of them. Nothing here
//! looks at the state.

use super::cell::*;
use super::event::*;
use super::table::{MACRO, NAMES, ROWS, UNKNOWN_COMMAND};
use super::Value::{Known, Unknown};
use super::{Firmware, Value};
use std::collections::{btree_map, BTreeMap};

const EXPRESSION: &str = "the value is an expression";
/// The name of the row for `T`, and the word for the number behind it.
const SELECT: &str = "T";
const NUMBER: &str = "#";
const BLOCKS: [&str; 4] = ["if", "elif", "else", "while"];

/// The events of a line, in the order in which this firmware meets them.
pub fn read(text: &str, firmware: Firmware) -> Line {
    let visible = visible(text, firmware.rules());
    let mut commands = Vec::new();
    if let Err(stop) = split(text.trim(), visible.trim(), firmware, &mut commands) {
        commands.push(cut_short(Fault::Stops(stop)));
    }
    Line {
        firmware,
        indentation: (!visible.trim().is_empty()).then(|| indentation(text)),
        commands,
    }
}

fn indentation(text: &str) -> usize {
    let blank = text.chars().take_while(|c| matches!(c, ' ' | '\t'));
    blank.fold(0, |at, c| if c == ' ' { at + 1 } else { at / 4 * 4 + 4 })
}

/// The line without its comment; what a firmware does not search for letters is blanked.
fn visible(text: &str, rules: &Rules) -> String {
    let mut seen = text.to_string();
    if rules.quotes_hide {
        seen = blank(&blank(&seen, '"', '"'), '{', '}');
    }
    seen.truncate(seen.find(';').unwrap_or(seen.len()));
    match rules.either_case {
        true => seen.to_uppercase(),
        false => seen,
    }
}

/// The text with only the first sign left of what stands between two.
fn blank(text: &str, open: char, close: char) -> String {
    let mut hidden = false;
    let keep = |c: &char| {
        let was = hidden;
        hidden = if was { *c != close } else { *c == open };
        !was
    };
    text.chars().filter(keep).collect()
}

/// `line` is `raw` as [`visible`] leaves it.
fn split(
    raw: &str,
    line: &str,
    firmware: Firmware,
    commands: &mut Vec<Command>,
) -> Result<(), Stop> {
    let rules = firmware.rules();
    let numbered = line_number(line, rules.line_number);
    let mut line = &line[numbered.unwrap_or(0)..];
    if let Some((before, _)) = line.split_once('*') {
        let verified = rules.checksum == Checksum::Verify && numbered.is_some();
        if verified && !checksum_holds(raw) {
            return Ok(());
        }
        if verified || rules.checksum == Checksum::Cut {
            line = before;
        }
    }
    if rules.length > 0 {
        line = line
            .char_indices()
            .nth(rules.length)
            .map_or(line, |(end, _)| &line[..end]);
    }
    let letters = line
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(line.len());
    let first = line[..letters].to_ascii_lowercase();
    if rules.control_flow.contains(&first.as_str()) {
        let words = vec![("WORD".to_string(), first)];
        commands.push(Spoken::new(firmware, "control flow", words).command());
        return Ok(());
    }
    while !line.is_empty() {
        if rules.every_command && !line.starts_with(['G', 'M', 'T']) {
            break;
        }
        let mut letters = line.char_indices().skip(1);
        let next = letters.find(|(_, c)| rules.every_command && matches!(c, 'G' | 'M'));
        let (one, rest) = line.split_at(next.map_or(line.len(), |(at, _)| at));
        let spoken = match rules.names {
            Names::Text => as_text(one, raw, numbered.is_some(), firmware)?,
            _ => as_letter(one, firmware),
        };
        commands.push(spoken.command());
        if rules.text_commands.contains(&spoken.name.as_str()) {
            break;
        }
        line = rest;
    }
    Ok(())
}

/// How many bytes at the start are a line number, if there is one.
fn line_number(line: &str, rule: LineNumber) -> Option<usize> {
    let rest = line.strip_prefix('N')?;
    let digits = |text: &str| text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let left = match rule {
        LineNumber::ToTheNextLetter => {
            let letter = |c: char| c.is_ascii_uppercase() || c == '_';
            if rest.starts_with(letter) {
                return None;
            }
            rest.find(|c| letter(c) || c == '*')
                .map_or(0, |at| rest.len() - at)
        }
        LineNumber::Number => {
            let after =
                rest.strip_prefix(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-'))?;
            after[after.len() - digits(after)..].trim_start().len()
        }
        LineNumber::Digits => rest[rest.len() - digits(rest)..].trim_start().len(),
    };
    Some(line.len() - left)
}

/// Whether the number behind `*` is the checksum of what stands before it.
fn checksum_holds(raw: &str) -> bool {
    let told = raw.match_indices('*').find_map(|(at, _)| {
        let text = &raw[at + 1..];
        let digits = text
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len());
        let rest = text[digits..].trim_start();
        let whole = (1..=3).contains(&digits) && (rest.is_empty() || rest.starts_with(';'));
        whole.then(|| text[..digits].parse::<u32>().ok()).flatten()
    });
    let before = raw.rfind('*').map_or(raw, |at| &raw[..at]);
    told == Some(u32::from(before.bytes().fold(0, |sum, byte| sum ^ byte)))
}

/// A command and its words, as the firmware splits them.
struct Spoken {
    firmware: Firmware,
    name: String,
    /// Of a `T`.
    number: Option<f64>,
    words: BTreeMap<String, String>,
    /// `NAME KEY=VALUE`
    extended: bool,
}

/// As Klipper reads it: the name is the text up to the second letter.
fn as_text(text: &str, raw: &str, numbered: bool, firmware: Firmware) -> Result<Spoken, Stop> {
    let letter = |c: char| c.is_ascii_uppercase() || c == '_';
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut before = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(|c| letter(c) || c == '*') {
        let value = &rest[..at];
        match pairs.last_mut() {
            Some(last) => last.1 = value.to_string(),
            None => before = value.to_string(),
        }
        let run = rest[at..]
            .find(|c| !letter(c))
            .unwrap_or(rest.len() - at)
            .max(1);
        pairs.push((rest[at..at + run].to_string(), String::new()));
        rest = &rest[at + run..];
    }
    let mut name = match pairs.last_mut() {
        Some(last) => {
            last.1 = rest.to_string();
            format!("{before}{}{}", pairs[0].0, pairs[0].1)
        }
        None => text.to_string(),
    };
    name = name.trim().to_string();
    trim(&mut pairs);
    if let Some(first) = name.split_whitespace().next() {
        if firmware.rules().text_commands.contains(&first) {
            name = first.to_string();
        }
    }
    if is_long_name(&name) && matches!(entry(&name), Some(Entry::Row(_))) {
        let at = raw.to_uppercase().find(&name).unwrap_or(0) + name.len();
        let mut raw = raw.get(at..).unwrap_or("");
        if numbered {
            let end = raw.trim_end_matches(|c: char| c.is_ascii_digit());
            if end.len() < raw.len() {
                raw = end.strip_suffix('*').unwrap_or(raw);
            }
        }
        let mut words = Vec::new();
        for word in shell_words(raw).ok_or(Stop::Malformed)? {
            let (key, value) = word.split_once('=').ok_or(Stop::Malformed)?;
            words.push((key.to_uppercase(), value.to_string()));
        }
        let spoken = Spoken::new(firmware, &name, words);
        return Ok(Spoken {
            extended: true,
            ..spoken
        });
    }
    Ok(Spoken::new(firmware, &name, pairs))
}

/// As Marlin and RepRapFirmware read it: a letter and a number.
fn as_letter(text: &str, firmware: Firmware) -> Spoken {
    let rules = firmware.rules();
    let unnamed = || Spoken::new(firmware, "macro", Vec::new());
    let Some(letter) = text.chars().next().filter(|c| "GMT".contains(*c)) else {
        return unnamed();
    };
    let mut rest = &text[1..];
    let spaced = match rules.names {
        Names::Spaced => rest.trim_start_matches(' '),
        _ => rest,
    };
    let unsigned = match rules.names {
        Names::Signed => spaced.strip_prefix('-').unwrap_or(spaced),
        _ => spaced,
    };
    let digits = leading_digits(unsigned);
    let mut name = letter.to_string();
    if digits > 0 {
        let number = unsigned[..digits].trim_start_matches('0');
        if unsigned.len() < spaced.len() && !number.is_empty() {
            name.push('-');
        }
        name += if number.is_empty() { "0" } else { number };
        rest = &unsigned[digits..];
    } else if letter != 'T' {
        return unnamed();
    } else {
        rest = spaced;
    }
    if let Some(after) = rest.strip_prefix('.') {
        let digits = leading_digits(after);
        let subcode = &after[..digits];
        if rules.subcode_counts && subcode.contains(|c| c != '0') {
            name = format!("{name}.{subcode}");
        }
        rest = &after[digits..];
    }
    let mut words: Vec<(String, String)> = Vec::new();
    let mut before = ' ';
    // T{global.t} is read as T T{global.t}.
    if name == SELECT && rest.trim_start().starts_with('{') {
        words.push((SELECT.to_string(), "{".to_string()));
    }
    let mut open = false;
    for c in rest.chars() {
        if c.is_ascii_uppercase() && !(rules.exponents && c == 'E' && before.is_ascii_digit()) {
            words.push((c.to_string(), String::new()));
            open = true;
        } else if let (true, Some(last)) = (open, words.last_mut()) {
            last.1.push(c);
        }
        before = c;
    }
    trim(&mut words);
    Spoken::new(firmware, &name, words)
}

/// Spaces around a number do not count, but those in quotes do.
fn trim(words: &mut [(String, String)]) {
    for (_, value) in words {
        *value = value.trim().to_string();
    }
}

fn leading_digits(text: &str) -> usize {
    text.find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len())
}

fn is_long_name(name: &str) -> bool {
    let start = name.as_bytes().iter().take(2);
    start
        .filter(|c| c.is_ascii_uppercase() || **c == b'_')
        .count()
        == 2
}

fn entry(name: &str) -> Option<Entry> {
    let at = NAMES.binary_search_by(|(known, _)| (*known).cmp(name));
    at.ok().map(|at| NAMES[at].1)
}

/// The words of a command as a shell splits them, which is how Klipper reads `NAME KEY=VALUE`; `None` if a quote stays open.
fn shell_words(text: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some('"'), '\\') => {
                let next = rest.next()?;
                let word = word.get_or_insert_with(String::new);
                if !matches!(next, '"' | '\\') {
                    word.push('\\');
                }
                word.push(next);
            }
            (None, '\\') => word.get_or_insert_with(String::new).push(rest.next()?),
            (None, '"' | '\'') => {
                word.get_or_insert_with(String::new);
                quote = Some(c);
            }
            (None, ' ' | '\t' | '\r' | '\n') => words.extend(word.take()),
            (None, ';' | '#') => break,
            _ => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// How much of the text is a number, `12.`, `-.5`, and `1E5` where that is one. A point alone is left to `parse` to refuse.
fn number_length(text: &str, exponents: bool) -> Option<usize> {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let whole = leading_digits(unsigned);
    let mut left = &unsigned[whole..];
    if let Some(after) = left.strip_prefix('.') {
        left = &after[leading_digits(after)..];
    } else if whole == 0 {
        return None;
    }
    if let Some(after) = left.strip_prefix('E').filter(|_| exponents) {
        let after = after.strip_prefix(['+', '-']).unwrap_or(after);
        let digits = leading_digits(after);
        if digits > 0 {
            left = &after[digits..];
        }
    }
    Some(text.len() - left.len())
}

/// The words, with the first or the last of equal ones. A line may have as many as it is long, so none is compared with all.
pub(super) fn by_name<K: Ord>(said: Vec<(K, String)>, first_counts: bool) -> BTreeMap<K, String> {
    let mut words = BTreeMap::new();
    for (key, value) in said {
        match words.entry(key) {
            btree_map::Entry::Occupied(_) if first_counts => {}
            btree_map::Entry::Occupied(mut old) => drop(old.insert(value)),
            btree_map::Entry::Vacant(new) => drop(new.insert(value)),
        }
    }
    words
}

fn cut_short(fault: Fault) -> Command {
    Command {
        events: vec![Guarded {
            when: Vec::new(),
            event: Event::Fault(fault),
        }],
        ..Command::default()
    }
}

impl Spoken {
    fn new(firmware: Firmware, name: &str, said: Vec<(String, String)>) -> Self {
        let words = by_name(said, firmware.rules().first_counts);
        let tool = name.strip_prefix(SELECT).filter(|_| entry(name).is_none());
        let tool = tool.filter(|n| {
            let n = n.strip_prefix('-').unwrap_or(n);
            !n.is_empty() && leading_digits(n) == n.len()
        });
        Spoken {
            firmware,
            name: tool.map_or(name, |_| SELECT).to_string(),
            number: tool.and_then(|number| number.parse().ok()),
            words,
            extended: false,
        }
    }

    fn cell(&self) -> Option<&'static Cell> {
        let on = self.firmware as usize;
        let row = match entry(&self.name) {
            Some(Entry::Neutral(on_each)) if on_each[on] => return None,
            Some(Entry::Row(row)) => row,
            // `control flow` and `macro` are names that no line can have, for they are not in capitals.
            _ if is_long_name(&self.name) => MACRO,
            _ => UNKNOWN_COMMAND,
        };
        ROWS[row][on]
            .as_ref()
            .or(ROWS[UNKNOWN_COMMAND][on].as_ref())
    }

    /// The table, asked about this command.
    fn command(&self) -> Command {
        let mut command = Command {
            name: self.name.clone(),
            ..Command::default()
        };
        if let Some(cell) = self.cell() {
            if let Err(fault) = self.fill(cell, &mut command) {
                command.events.push(Guarded {
                    when: Vec::new(),
                    event: Event::Fault(fault),
                });
            }
        }
        command.opens_block = self.text("WORD").is_some_and(|word| BLOCKS.contains(&word));
        command
    }

    fn fill(&self, cell: &Cell, command: &mut Command) -> Result<(), Fault> {
        for word in cell.whole {
            let text = self.text(word).unwrap_or("0");
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            if digits.is_empty() || leading_digits(digits) < digits.len() {
                return Err(Fault::Stops(Stop::NoWholeNumber(word)));
            }
        }
        for (tests, fields, reason) in cell.may {
            if let Some(when) = self.ask(tests)? {
                command.besides.push(Guarded {
                    when,
                    event: Event::Opaque(fields, reason),
                });
            }
        }
        for (tests, what) in cell.run {
            let Some(when) = self.ask(tests)? else {
                continue;
            };
            let event = match self.event(what) {
                Ok(Some(event)) => event,
                Ok(None) => continue,
                // Only if the event would have happened.
                Err(fault) => Event::Fault(fault),
            };
            command.events.push(Guarded { when, event });
        }
        Ok(())
    }

    /// What is left to ask of the state; `None` if the words already say no.
    fn ask(&self, tests: &[Test]) -> Result<Option<Vec<Question>>, Fault> {
        let (mut left, mut no) = (Vec::new(), false);
        for test in tests {
            let answer = match *test {
                Test::NoWords => {
                    let mut found = false;
                    for axis in ["X", "Y", "Z", "E"] {
                        found = found || self.word(axis)?.is_some();
                    }
                    !found
                }
                Test::Axis(there) => {
                    ["X", "Y", "Z"].iter().any(|a| self.text(a).is_some()) == there
                }
                Test::Letter(word, there) => self.text(word).is_some() == there,
                Test::Word(word, there) => self.word(word)?.is_some() == there,
                Test::Text(word, wanted) => self.text(word) == Some(wanted),
                Test::Number(word, ref compare, than) => match self.word(word)? {
                    None => false,
                    Some(Known(value)) => compare.holds(value, than),
                    Some(Unknown(reason)) => {
                        left.push(Question::Open(reason));
                        true
                    }
                },
                Test::NoCentre => {
                    let of = self.no_centre()?;
                    left.push(Question::NoCentre(of));
                    true
                }
                Test::ToolChanges => {
                    let to = match self.word(NUMBER)? {
                        None => self.tool_index("EXTRUDER")?.map(Known),
                        some => some,
                    };
                    left.push(Question::ToolChanges(to));
                    true
                }
                Test::NoTool => {
                    left.push(Question::NoTool);
                    true
                }
                Test::Distance(distance) => {
                    left.push(Question::Distance(distance));
                    true
                }
                Test::Feed(feed) => {
                    left.push(Question::Feed(feed));
                    true
                }
            };
            no = no || !answer;
        }
        Ok((!no).then_some(left))
    }

    /// For the planes XY, XZ and YZ. A 0 counts as no centre.
    fn no_centre(&self) -> Result<[bool; 3], Fault> {
        let mut of = [true; 3];
        for (none, letters) in of.iter_mut().zip([["I", "J"], ["I", "K"], ["J", "K"]]) {
            for letter in letters {
                *none = *none && matches!(self.word(letter)?, None | Some(Known(0.0)));
            }
        }
        Ok(of)
    }

    fn event(&self, what: &Do) -> Result<Option<Event>, Fault> {
        let set = |event: fn(Amount) -> Event, to| Ok(self.amount(to)?.map(event));
        let on = |axis: usize, event: fn(usize, Amount) -> Event, to| {
            Ok(self.amount(to)?.map(|amount| event(axis, amount)))
        };
        let of = |event: fn(Whose, Amount) -> Event, tools, to| match self.amount(to)? {
            Some(amount) => Ok(self.whose(tools)?.map(|whose| event(whose, amount))),
            None => Ok(None),
        };
        match *what {
            Do::Move(kind) => Ok(Some(Event::Move(self.motion(kind)))),
            Do::Home => {
                let named = ["X", "Y", "Z"].map(|axis| self.text(axis).is_some());
                let all = named == [false; 3];
                Ok(Some(Event::Home(named.map(|named| named || all))))
            }
            Do::Retract => Ok(Some(Event::Retract)),
            Do::Ignore => Ok(Some(Event::Ignore)),
            Do::Stop(statement) => Ok(Some(Event::Stop(statement))),
            Do::Forget(fields, reason) => Ok(Some(Event::Opaque(fields, reason))),
            Do::Lose(fields, reason) => Ok(Some(Event::OpaqueLine(fields, reason))),
            Do::Mode(mode) => Ok(Some(Event::SetMode(mode))),
            Do::NoTool => Ok(Some(Event::SelectTool(None))),
            Do::Place(axis, to) => on(axis, Event::SetPosition, to),
            Do::ShiftTo(axis, to) => on(axis, Event::SetOffset, to),
            Do::ShiftBy(axis, by) => on(axis, Event::ShiftOffset, by),
            Do::Tool(to) => set(|to| Event::SelectTool(Some(to.value)), to),
            Do::E(to) => set(Event::SetE, to),
            Do::Feedrate(to) => set(Event::SetFeedrate, to),
            Do::Bed(to) => set(Event::SetBed, to),
            Do::Fan(to) => set(Event::SetFan, to),
            Do::Speed(to) => set(Event::SetSpeed, to),
            Do::Nozzle(ref tools, to) => of(Event::SetNozzle, tools, to),
            Do::Flow(ref tools, to) => of(Event::SetFlow, tools, to),
        }
    }

    fn motion(&self, kind: super::Kind) -> Motion {
        let mut motion = Motion {
            kind,
            axes: [None; 3],
            e: None,
            turn: (kind == super::Kind::Arc).then(|| self.turn()),
            fault: None,
        };
        let words = motion.axes.iter_mut().chain([&mut motion.e]);
        for (word, letter) in words.zip(["X", "Y", "Z", "E"]) {
            match self.word(letter) {
                Ok(value) => *word = value,
                Err(fault) => {
                    motion.fault = Some(fault);
                    break;
                }
            }
        }
        motion
    }

    fn turn(&self) -> Turn {
        let along = |letter| match self.word(letter) {
            Ok(value) => value.unwrap_or(Known(0.0)),
            Err(_) => Unknown("the centre cannot be read"),
        };
        Turn {
            clockwise: self.name == "G2",
            to_centre: match self.text("R") {
                Some(_) => [Unknown("R gives the radius of an arc and not its centre"); 2],
                None => ["I", "J"].map(along),
            },
        }
    }

    /// The first of the terms whose word is there, worked out as far as the state is not needed.
    fn amount(&self, terms: Terms) -> Result<Option<Amount>, Fault> {
        for term in terms {
            if let Some(mut value) = self.source(&term.of)? {
                let mut then = term.then;
                while let [(operator, Operand::Number(by)), rest @ ..] = then {
                    value = operator.of(value, Known(*by));
                    then = rest;
                }
                return Ok(Some(Amount { value, then }));
            }
        }
        Ok(None)
    }

    fn source(&self, source: &Source) -> Result<Option<Value<f64>>, Fault> {
        Ok(match source {
            Source::Number(number) => Some(Known(*number)),
            Source::Word(function, word) => self
                .word(word)?
                .map(|value| value.map(|value| function.of(value))),
            Source::ToolIndex(word) => self.tool_index(word)?.map(Known),
        })
    }

    fn whose(&self, tools: &Tools) -> Result<Option<Whose>, Fault> {
        let Tools::One {
            named,
            active,
            otherwise,
        } = tools
        else {
            return Ok(Some(Whose::Every));
        };
        if let Some(source) = named {
            if let Some(tool) = self.source(source)? {
                return Ok(Some(Whose::Tool(tool)));
            }
        }
        Ok(active.then_some(Whose::Active(*otherwise)))
    }

    fn tool_index(&self, word: &str) -> Result<Option<f64>, Fault> {
        let Some(name) = self.text(word) else {
            return Ok(None);
        };
        let number = name.strip_prefix("extruder").map(|n| match n {
            "" => Some(0.0),
            _ if leading_digits(n) == n.len() => n.parse().ok(),
            _ => None,
        });
        let unknown = Fault::Stops(Stop::NoExtruder);
        number.flatten().map(Some).ok_or(unknown)
    }

    /// The text behind a word, or the name of the command.
    fn text(&self, word: &str) -> Option<&str> {
        if word == "NAME" {
            return Some(&self.name);
        }
        self.words.get(word).map(String::as_str)
    }

    /// The number behind a word, `None` if the command does not have it.
    fn word(&self, word: &'static str) -> Result<Option<Value<f64>>, Fault> {
        let rules = self.firmware.rules();
        if word == NUMBER {
            return match self.number {
                None if rules.names == Names::Signed => self.word(SELECT),
                number => Ok(number.map(Known)),
            };
        }
        let Some(text) = self.text(word) else {
            return Ok(None);
        };
        if rules.quotes_hide && text.starts_with('{') {
            return Ok(Some(Unknown(EXPRESSION)));
        }
        let value = if self.extended {
            text.trim().parse().ok()
        } else {
            let length = number_length(text, rules.exponents);
            let length = length.filter(|length| !rules.whole_number || *length == text.len());
            length.and_then(|length| text[..length].parse().ok())
        };
        if let Some(value) = value {
            return Ok(Some(Known(value)));
        }
        let moves = rules.moves.contains(&self.name.as_str());
        let what = match moves {
            true => rules.no_number_in_move,
            false => rules.no_number,
        };
        match what {
            NoNumber::Stops => Err(Fault::Stops(Stop::NoNumber(word))),
            NoNumber::Refused => Err(Fault::Refused(word)),
            NoNumber::Absent => Ok(None),
        }
    }
}

impl Compare {
    fn holds(&self, a: f64, b: f64) -> bool {
        match self {
            Compare::Is => a == b,
            Compare::IsNot => a != b,
            Compare::Below => a < b,
            Compare::AtMost => a <= b,
            Compare::Above => a > b,
            Compare::AtLeast => a >= b,
        }
    }
}

impl Function {
    fn of(&self, value: f64) -> f64 {
        match self {
            Function::Same => value,
            Function::Int => value.trunc(),
            Function::Byte => value.trunc().clamp(0.0, 255.0),
            Function::ShareOf255 => (value / 255.0).min(1.0),
            Function::IntShareOf255 => (value.trunc() / 255.0).min(1.0),
            Function::ShareOr255 => match value > 1.0 {
                true => (value / 255.0).min(1.0),
                false => value.max(0.0),
            },
        }
    }
}
