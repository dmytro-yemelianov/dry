//! The one state of the printer (ADR 0004, step 4): [`read()`] gives the events of a line, [`State::step`] moves the state.
//!
//! `complete.rs` reads with it what Dry wrote. Import, verify, rewrite and emit move to it one at a time. What a command
//! does stands in `table.rs`, which `conformance/machine-model/rust_table.py` makes from `effects.toml`; here is only how
//! to read it. `tools/state_model_diff.py` compares the state after every line with the interpreter of the machine model.
//!
//! It uses nothing else of the crate, so that `examples/run_programs.rs` can include it without a public interface.

mod cell;
mod event;
mod read;
mod state;
#[rustfmt::skip]
mod table;
#[cfg(test)]
mod tests;
mod unnamed;

pub use read::read;
pub use state::{Kind, Move, PerTool, State, Step};
pub use unnamed::Machine;
#[allow(unused_imports)]
// For `complete.rs`. The example, which has its own copy of this module, uses `Tool` only
pub use {
    event::{Event, Stop, Whose},
    state::{Distance, Field, Tool},
};

/// Why a value is unknown: the words of the table, or [`FIRMWARES_DIFFER`].
pub type Reason = &'static str;

/// Nobody named the firmware, and Klipper, Marlin and RepRapFirmware do not have the same value.
pub const FIRMWARES_DIFFER: Reason = "firmwares differ";

/// A value of the state. Whatever is worked out from an unknown value is unknown for the first reason.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<T> {
    Known(T),
    Unknown(Reason),
}

use Value::{Known, Unknown};

impl<T> Value<T> {
    pub fn map<U>(self, with: impl FnOnce(T) -> U) -> Value<U> {
        self.and_then(|value| Known(with(value)))
    }

    pub fn and_then<U>(self, with: impl FnOnce(T) -> Value<U>) -> Value<U> {
        match self {
            Known(value) => with(value),
            Unknown(reason) => Unknown(reason),
        }
    }

    pub fn is_known(&self) -> bool {
        matches!(self, Known(_))
    }
}

/// Which firmware reads the file. What each does with a command stands in the table in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Firmware {
    Klipper,
    Marlin,
    #[allow(clippy::enum_variant_names)] // it is its name
    RepRapFirmware,
}

impl Firmware {
    pub const ALL: [Firmware; 3] = [Self::Klipper, Self::Marlin, Self::RepRapFirmware];

    fn rules(self) -> &'static cell::Rules {
        &table::RULES[self as usize]
    }
}
