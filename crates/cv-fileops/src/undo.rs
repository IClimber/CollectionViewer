//! Історія файлових операцій для Undo й Redo.

use cv_core::history::History;

use crate::error::Error;
use crate::operation::{Context, FileOperation};

/// Зроблені й скасовані операції.
#[derive(Debug, Default)]
pub struct UndoHistory(History<FileOperation>);

impl UndoHistory {
    /// Порожня історія.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Запам'ятовує виконану операцію, якщо в ній є що скасовувати; скасовані до неї більше
    /// не повторити.
    pub fn add(&mut self, operation: FileOperation) {
        if operation.can_undo() {
            self.0.add(operation);
        }
    }

    /// Забуває все.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Скасовує останню операцію. `None` — скасовувати нічого.
    ///
    /// Операція, яку не вдалося скасувати до кінця, з історії зникає, щоб не загороджувати
    /// попередніх; а якщо скасування лише зупинили, його можна продовжити.
    pub fn undo(&mut self, context: &Context<'_>) -> Option<Vec<Error>> {
        if self.0.is_at_end() {
            self.0.move_back();
        }
        let errors = self.0.current_mut()?.undo(context);
        if errors.is_empty() {
            self.0.move_back();
        } else if !errors.iter().all(Error::is_cancelled) {
            self.0.remove_current();
        }
        Some(errors)
    }

    /// Повторює наступну скасовану операцію. `None` — повторювати нічого.
    ///
    /// Операція, з якої не повторилося нічого, з історії зникає.
    pub fn redo(&mut self, context: &Context<'_>) -> Option<Vec<Error>> {
        self.0.move_forward();
        let operation = self.0.current_mut()?;
        let errors = operation.run(context);
        if !operation.can_undo() {
            self.0.remove_current();
        }
        Some(errors)
    }
}
