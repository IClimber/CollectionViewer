//! Історія для скасування й повтору: відвідані теки, файлові операції.
//!
//! Це рівний ланцюжок із вказівником, який може стояти й перед першим записом, і за
//! останнім — саме так його бачить інтерфейс: «можна скасувати» означає, що вказівник не
//! на початку, «можна повторити» — що не в кінці. Новий запис обрізає все, що йшло далі.

/// Де стоїть вказівник.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    /// Перед першим записом.
    Start,
    /// На записі з цим номером; номер завжди менший за кількість записів.
    At(usize),
    /// За останнім записом.
    End,
}

/// Ланцюжок записів із вказівником.
#[derive(Debug, Clone)]
pub struct History<T> {
    items: Vec<T>,
    position: Position,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> History<T> {
    /// Порожня історія: вказівник на початку.
    #[must_use]
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            position: Position::Start,
        }
    }

    /// Запис під вказівником; його немає на початку й у кінці.
    #[must_use]
    pub fn current(&self) -> Option<&T> {
        match self.position {
            Position::At(index) => self.items.get(index),
            Position::Start | Position::End => None,
        }
    }

    /// Запис під вказівником, щоб його змінити.
    pub fn current_mut(&mut self) -> Option<&mut T> {
        match self.position {
            Position::At(index) => self.items.get_mut(index),
            Position::Start | Position::End => None,
        }
    }

    /// Чи стоїть вказівник перед першим записом.
    #[must_use]
    pub fn is_at_start(&self) -> bool {
        self.position == Position::Start
    }

    /// Чи стоїть вказівник за останнім записом.
    #[must_use]
    pub fn is_at_end(&self) -> bool {
        self.position == Position::End
    }

    /// Запис перед вказівником.
    #[must_use]
    pub fn previous(&self) -> Option<&T> {
        match self.position {
            Position::Start | Position::At(0) => None,
            Position::At(index) => self.items.get(index - 1),
            Position::End => self.items.last(),
        }
    }

    /// Запис після вказівника.
    #[must_use]
    pub fn next(&self) -> Option<&T> {
        match self.position {
            Position::Start => self.items.first(),
            Position::At(index) => self.items.get(index + 1),
            Position::End => None,
        }
    }

    /// Пересуває вказівник назад, якщо є куди.
    pub fn move_back(&mut self) {
        self.position = match self.position {
            Position::Start | Position::At(0) => Position::Start,
            Position::At(index) => Position::At(index - 1),
            Position::End => self
                .items
                .len()
                .checked_sub(1)
                .map_or(Position::Start, Position::At),
        };
    }

    /// Пересуває вказівник уперед, якщо є куди.
    pub fn move_forward(&mut self) {
        self.position = match self.position {
            Position::Start if self.items.is_empty() => Position::End,
            Position::Start => Position::At(0),
            Position::At(index) if index + 1 < self.items.len() => Position::At(index + 1),
            Position::At(_) | Position::End => Position::End,
        };
    }

    /// Додає запис після вказівника й обрізає все, що йшло далі.
    ///
    /// З кінця нічого не обрізається: запис стає за останнім.
    pub fn add(&mut self, item: T) {
        self.items.truncate(self.after());
        self.items.push(item);
        self.position = Position::At(self.items.len() - 1);
    }

    /// Прибирає всі записи.
    pub fn clear(&mut self) {
        self.items.clear();
        self.position = Position::Start;
    }

    /// Прибирає запис під вказівником і віддає його.
    ///
    /// Вказівник стає на попередній запис. Якщо вказівник не на записі, не робить нічого.
    pub fn remove_current(&mut self) -> Option<T> {
        let Position::At(index) = self.position else {
            return None;
        };

        let item = self.items.remove(index);
        self.position = index.checked_sub(1).map_or(Position::Start, Position::At);
        Some(item)
    }

    /// Записи після вказівника, від найближчого.
    pub fn forward(&self) -> impl Iterator<Item = &T> {
        self.items[self.after()..].iter()
    }

    /// Записи перед вказівником, від найближчого.
    pub fn back(&self) -> impl Iterator<Item = &T> {
        self.items[..self.before()].iter().rev()
    }

    /// Номер першого запису після вказівника; `items.len()`, якщо такого немає.
    fn after(&self) -> usize {
        match self.position {
            Position::Start => 0,
            Position::At(index) => index + 1,
            Position::End => self.items.len(),
        }
    }

    /// Скільки записів стоїть перед вказівником.
    fn before(&self) -> usize {
        match self.position {
            Position::Start => 0,
            Position::At(index) => index,
            Position::End => self.items.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled() -> History<&'static str> {
        let mut history = History::new();
        history.add("a");
        history.add("b");
        history.add("c");
        history
    }

    #[test]
    fn a_new_record_cuts_off_what_came_after() {
        let mut history = filled();
        history.move_back();
        history.add("d");

        // Новий запис став за «b», а «c» обрізано.
        assert_eq!(history.current(), Some(&"d"));
        assert_eq!(history.back().collect::<Vec<_>>(), [&"b", &"a"]);
        assert_eq!(history.forward().count(), 0);
    }

    #[test]
    fn the_pointer_stops_at_both_ends() {
        let mut history = filled();
        for _ in 0..5 {
            history.move_back();
        }
        assert!(history.is_at_start());
        assert_eq!(history.current(), None);
        assert_eq!(history.next(), Some(&"a"));

        for _ in 0..5 {
            history.move_forward();
        }
        assert!(history.is_at_end());
        assert_eq!(history.previous(), Some(&"c"));
    }

    #[test]
    fn adding_from_the_end_keeps_everything() {
        let mut history = filled();
        history.move_forward();
        assert!(history.is_at_end());

        history.add("d");
        assert_eq!(history.back().collect::<Vec<_>>(), [&"c", &"b", &"a"]);
    }

    #[test]
    fn removing_the_current_record_steps_back() {
        let mut history = filled();
        history.move_back();
        assert_eq!(history.remove_current(), Some("b"));
        assert_eq!(history.current(), Some(&"a"));
        assert_eq!(history.forward().collect::<Vec<_>>(), [&"c"]);
    }

    #[test]
    fn removing_nothing_at_the_ends() {
        let mut history = filled();
        history.move_forward();
        assert_eq!(history.remove_current(), None);
        assert!(history.is_at_end());
    }

    #[test]
    fn clearing_leaves_an_empty_chain() {
        let mut history = filled();
        history.clear();
        assert!(history.is_at_start());
        assert_eq!(history.next(), None);
        assert_eq!(history.back().count(), 0);
    }
}
