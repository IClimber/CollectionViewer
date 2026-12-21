//! Що робить кидання елементів у теку: правила Провідника Windows.

use std::path::Path;

use crate::disk;
use crate::transfer::Transfer;

/// Що станеться з кинутими елементами.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAction {
    /// Нічого.
    Nothing,
    /// Скопіюються.
    Copy,
    /// Перенесуться.
    Move,
}

/// Клавіші, затиснуті під час перетягування.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Ctrl: копіювати.
    pub copy: bool,
    /// Shift: перенести.
    pub moves: bool,
}

impl DropAction {
    /// Ctrl копіює, Shift переносить; без них чи з обома в межах тому елементи переносяться,
    /// а на інший копіюються. У себе саму чи глибше теку не кинути, а перенесення туди, де
    /// елементи вже лежать, нічого не робить.
    #[must_use]
    pub fn choose(sources: Vec<String>, directory: String, modifiers: Modifiers) -> Self {
        let moves = if modifiers.copy == modifiers.moves {
            !sources
                .iter()
                .any(|source| disk::is_on_other_volume(Path::new(source), Path::new(&directory)))
        } else {
            modifiers.moves
        };
        let transfer = Transfer {
            sources,
            directory,
            moves,
        };
        if transfer.check().is_err() {
            Self::Nothing
        } else if moves {
            Self::Move
        } else {
            Self::Copy
        }
    }

    /// Те, що дозволяє програма, з якої тягнуть: недозволене перенесення стає копіюванням.
    #[must_use]
    pub fn allowed(self, copy: bool, moves: bool) -> Self {
        match self {
            Self::Move if moves => Self::Move,
            Self::Move | Self::Copy if copy => Self::Copy,
            _ => Self::Nothing,
        }
    }
}
