//! Історія файлових операцій для Undo й Redo.

use cv_core::history::History;

use crate::error::Error;
use crate::operation::{Context, FileOperation};

/// Чим скінчилося прохання скасувати чи повторити операцію.
#[derive(Debug)]
pub enum Attempt {
    /// Зроблено; тут помилки кроків, які не вдалися.
    Done(Vec<Error>),
    /// Не зроблено нічого: ці елементи зникли б назавжди, а згоди на це немає.
    NeedsConsent(Vec<String>),
}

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

    /// Скасовує останню операцію. `None` — скасовувати нічого.
    ///
    /// `agreed` — на втрату чого вже погодилися: те, що назвав [`Attempt::NeedsConsent`].
    ///
    /// Операція, яку не вдалося скасувати до кінця, з історії зникає, щоб не загороджувати
    /// попередніх; а якщо скасування лише зупинили, його можна продовжити.
    pub fn undo(&mut self, agreed: &[String], context: &Context<'_>) -> Option<Attempt> {
        if self.0.is_at_end() {
            self.0.move_back();
        }
        let operation = self.0.current_mut()?;
        match operation.lost_by_undo(context.cancel) {
            Ok(lost) if lost != agreed => return Some(Attempt::NeedsConsent(lost)),
            Ok(_) => {}
            Err(error) => return Some(Attempt::Done(vec![error])),
        }
        let errors = operation.undo(context);
        if errors.is_empty() {
            self.0.move_back();
        } else if !errors.iter().all(Error::is_cancelled) {
            self.0.remove_current();
        }
        Some(Attempt::Done(errors))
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
