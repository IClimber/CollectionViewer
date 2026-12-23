//! Історія файлових операцій для Undo й Redo.

use std::collections::HashSet;

use cv_core::history::History;

use crate::error::Error;
use crate::operation::{Context, FileOperation};

/// Чим скінчилося прохання скасувати чи повторити операцію.
#[derive(Debug)]
pub enum Attempt {
    /// Зроблено; тут помилки кроків, які не вдалися.
    Done(Vec<Error>),
    /// Не зроблено нічого: ці елементи зникли б назавжди, а згоди на це немає. Скасування їх
    /// видалило б, а повтор поклав би на їхнє місце інші.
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
        let operation = self.0.current_mut()?;
        let lost = operation.lost_by_undo(context.cancel);
        if let Err(cancelled) = context.cancel.check() {
            return Some(Attempt::Done(vec![cancelled.into()]));
        }
        if !is_agreed(&lost, agreed) {
            return Some(Attempt::NeedsConsent(lost));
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
    /// `agreed` — які файли вже погодилися замінити: ті, що назвав [`Attempt::NeedsConsent`].
    ///
    /// Операція, з якої не повторилося нічого, з історії зникає.
    pub fn redo(&mut self, agreed: &[String], context: &Context<'_>) -> Option<Attempt> {
        let replaced = self.0.next()?.replaced_by_redo();
        if !is_agreed(&replaced, agreed) {
            return Some(Attempt::NeedsConsent(replaced));
        }
        self.0.move_forward();
        let operation = self.0.current_mut()?;
        operation.allow_replacing(&replaced);
        let errors = operation.run(context);
        if !operation.can_undo() {
            self.0.remove_current();
        }
        Some(Attempt::Done(errors))
    }
}

/// Чи погодилися втратити все це. Доки питали, частина могла зникнути й сама.
fn is_agreed(lost: &[String], agreed: &[String]) -> bool {
    let agreed: HashSet<_> = agreed.iter().collect();
    lost.iter().all(|path| agreed.contains(path))
}
