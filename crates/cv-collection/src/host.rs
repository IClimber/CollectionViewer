//! Одна відкрита колекція й черга до неї.
//!
//! Зміни колекції йдуть по одній: крок файлової операції змінює диск і записує це в базу під
//! одним замком, тож між зміною на диску й записом про неї не проходить жодна інша. Інакше,
//! наприклад, перейменування теки, що пройшло між видаленням файла з неї й записом про це,
//! перенесло б у базі й видалений файл.
//!
//! Кроки, що колекцію не змінюють, ідуть паралельно з усім, але відкриття й закриття чекають,
//! доки вони скінчаться, а нові такі кроки — доки скінчиться відкриття чи закриття.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cv_core::cancel::Cancel;

use crate::collection::Collection;
use crate::error::{Error, Result};
use crate::lock;
use crate::operation::Change;
use crate::place::Links;

/// Як часто той, хто чекає, перевіряє, чи не попросили його зупинитися.
const CANCEL_CHECK: Duration = Duration::from_millis(50);

/// Місце для однієї відкритої колекції. Усі операції програми йдуть через той самий `Host`.
#[derive(Debug, Default)]
pub struct Host {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct State {
    open: Option<Arc<Collection>>,
    /// Замок тримає крок у колекції, відкриття, закриття чи звірка.
    is_taken: bool,
    /// Замок тримає хтось, поруч із ким не можуть іти й кроки поза колекцією.
    is_exclusive: bool,
    /// Скільки триває кроків поза колекцією.
    free_steps: usize,
    /// Хто чекає на замок. По черзі, а не хто встигне: операція з тисяч кроків щоразу
    /// відпускає замок лише на мить, і решта могла б не дочекатися його до її кінця.
    queue: VecDeque<u64>,
    last_ticket: u64,
}

impl State {
    fn new_ticket(&mut self) -> u64 {
        self.last_ticket += 1;
        self.last_ticket
    }

    /// Бере замок, якщо він вільний і черга дійшла до `ticket`; інакше стає в неї.
    fn try_take(&mut self, ticket: u64) -> bool {
        let is_next = !self.is_taken && self.queue.front().is_none_or(|&first| first == ticket);
        if is_next {
            self.is_taken = true;
        } else if !self.queue.contains(&ticket) {
            self.queue.push_back(ticket);
        }
        is_next
    }

    fn is_open(&self, collection: Option<&Arc<Collection>>) -> bool {
        self.open.as_ref().map(Arc::as_ptr) == collection.map(Arc::as_ptr)
    }
}

/// Утримання замка: відпускає його, коли зникає.
#[derive(Debug)]
pub(crate) struct Guard<'a> {
    host: &'a Host,
    held: Held,
}

#[derive(Debug)]
enum Held {
    /// Крок поза колекцією.
    Free,
    /// Крок змінює цю колекцію.
    Step(Arc<Collection>),
    /// Відкриття, закриття чи звірка.
    Exclusive,
}

impl Guard<'_> {
    /// Колекція, яку змінює крок; доки він триває, її не змінює ніхто інший.
    pub(crate) fn collection(&self) -> Option<&Arc<Collection>> {
        match &self.held {
            Held::Step(collection) => Some(collection),
            Held::Free | Held::Exclusive => None,
        }
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.host.state);
        match self.held {
            Held::Free => state.free_steps -= 1,
            Held::Step(_) | Held::Exclusive => {
                state.is_exclusive = false;
                state.is_taken = false;
            }
        }
        drop(state);
        self.host.changed.notify_all();
    }
}

impl Host {
    /// Поки без колекції.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Відкрита колекція.
    #[must_use]
    pub fn collection(&self) -> Option<Arc<Collection>> {
        lock(&self.state).open.clone()
    }

    /// Відкриває колекцію в теці `root` (повний шлях). Нову спершу індексує: `progress` дістає
    /// кількість елементів. Якщо вона вже відкрита, повертає її.
    ///
    /// # Errors
    ///
    /// Відкрито іншу, попросили зупинитися, теку не прочитати, база новіша за програму,
    /// помилка диска чи `SQLite`.
    pub fn open(
        &self,
        root: &str,
        with_hidden: bool,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Arc<Collection>> {
        // Після кроків, що вже йдуть: інакше індекс побудувався б з напівзміненого диска.
        let _exclusive = self.enter_exclusive(cancel)?;
        if let Some(open) = self.collection() {
            return if open.place().relative(root).as_deref() == Some("") {
                Ok(open)
            } else {
                Err(Error::AnotherOpen)
            };
        }

        let collection = Arc::new(Collection::open(root, with_hidden, cancel, progress)?);
        if let Err(error) = collection.reconcile_pending() {
            log::error!("Failed to reconcile interrupted operations: {error}");
        }
        lock(&self.state).open = Some(Arc::clone(&collection));
        Ok(collection)
    }

    /// Закриває колекцію, якщо вона відкрита, після кроку, що вже йде: він має записати свою
    /// зміну.
    ///
    /// # Errors
    ///
    /// Помилка `SQLite`; колекцію однаково закрито.
    pub fn close(&self) -> Result<()> {
        self.close_or_cancel(&Cancel::new())
    }

    /// Те саме, але чекати на крок можна перестати.
    ///
    /// # Errors
    ///
    /// Попросили зупинитися: колекція лишається відкритою. Або помилка `SQLite`; тоді її
    /// однаково закрито.
    pub fn close_or_cancel(&self, cancel: &Cancel) -> Result<()> {
        // Одразу: крок, на який далі чекаємо, може не скінчитися до виходу з програми.
        if let Some(open) = self.collection() {
            open.flush_scan_results();
        }
        let _exclusive = self.enter_exclusive(cancel)?;
        let open = lock(&self.state).open.take();
        open.map_or(Ok(()), |open| open.close())
    }

    /// Звіряє теку відкритої колекції з диском на всю глибину (Ctrl+R). Повертає теки, які не
    /// вдалося прочитати: їхні записи лишилися, як були.
    ///
    /// # Errors
    ///
    /// Колекцію закрито, тека поза нею, попросили зупинитися чи помилка `SQLite`; тоді в
    /// колекції нічого не змінилось.
    pub fn sync(
        &self,
        directory: &str,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Vec<String>> {
        // Між зміною диска й записом про неї звірка побачила б диск, якого ще немає в базі.
        let _exclusive = self.enter_exclusive(cancel)?;
        self.collection()
            .ok_or(Error::Closed)?
            .sync(directory, cancel, progress)
    }

    /// Чи змінила б ця зміна диска відкриту колекцію. Нічого не чекає, тож відповідь лише
    /// попередня: остаточно вирішує крок ([`crate::operation::Operation::step`]).
    ///
    /// # Errors
    ///
    /// Поки колекція відкрита, цього змінювати не можна.
    pub fn check(&self, change: &Change) -> Result<bool> {
        changes(
            self.collection().as_ref(),
            &change.paths(),
            &mut Links::default(),
        )
    }

    /// Починає крок, що змінює на диску ці шляхи. Крок поза колекцією ні на кого не чекає,
    /// крім відкриття й закриття.
    pub(crate) fn enter_step(
        &self,
        paths: &[&str],
        links: &mut Links,
        waiting: &mut dyn FnMut(bool),
        cancel: &Cancel,
    ) -> Result<Guard<'_>> {
        let ticket = lock(&self.state).new_ticket();
        let mut is_waiting = false;
        let entered = self.wait_for_step(ticket, paths, links, cancel, &mut || {
            if !is_waiting {
                is_waiting = true;
                waiting(true);
            }
        });
        self.leave_queue(ticket);
        if is_waiting {
            waiting(false);
        }
        entered
    }

    fn wait_for_step(
        &self,
        ticket: u64,
        paths: &[&str],
        links: &mut Links,
        cancel: &Cancel,
        waiting: &mut dyn FnMut(),
    ) -> Result<Guard<'_>> {
        loop {
            // Без замка стану: шлях може вести на диск, що довго не відповідає.
            let open = self.collection();
            let open = open.as_ref();
            let is_changed = changes(open, paths, links)?;
            let changed = open.filter(|_| is_changed);
            if let Some(guard) = self.wait_for_turn(ticket, open, changed, cancel, waiting)? {
                // Поки чекали, інші кроки могли змінити посилання, і шляхи ведуть уже не туди.
                links.clear();
                if changes(open, paths, links)? == is_changed {
                    return Ok(guard);
                }
            }
            links.clear();
        }
    }

    /// Чекає, доки можна почати крок, що змінює колекцію `changed` або, якщо це `None`, нічого
    /// в колекції не змінює. `None` — тим часом колекцію `open` закрили чи відкрили іншу.
    fn wait_for_turn(
        &self,
        ticket: u64,
        open: Option<&Arc<Collection>>,
        changed: Option<&Arc<Collection>>,
        cancel: &Cancel,
        waiting: &mut dyn FnMut(),
    ) -> Result<Option<Guard<'_>>> {
        let mut state = lock(&self.state);
        while state.is_open(open) {
            if let Some(changed) = changed {
                if state.try_take(ticket) {
                    return Ok(Some(self.guard(Held::Step(Arc::clone(changed)))));
                }
            } else if !state.is_exclusive {
                state.free_steps += 1;
                return Ok(Some(self.guard(Held::Free)));
            }
            drop(state);
            waiting();
            cancel.check()?;
            state = self.wait(lock(&self.state));
        }
        Ok(None)
    }

    /// Після всіх початих кроків, і жоден новий не почнеться до кінця.
    fn enter_exclusive(&self, cancel: &Cancel) -> Result<Guard<'_>> {
        let ticket = lock(&self.state).new_ticket();
        let entered = self.wait_for_exclusive(ticket, cancel);
        self.leave_queue(ticket);
        entered
    }

    fn wait_for_exclusive(&self, ticket: u64, cancel: &Cancel) -> Result<Guard<'_>> {
        let mut state = lock(&self.state);
        while !state.try_take(ticket) {
            cancel.check()?;
            state = self.wait(state);
        }
        state.is_exclusive = true;
        drop(state);

        let guard = self.guard(Held::Exclusive);
        // Після `guard`: він, зникаючи, теж бере стан.
        let mut state = lock(&self.state);
        while state.free_steps > 0 {
            cancel.check()?;
            state = self.wait(state);
        }
        drop(state);
        Ok(guard)
    }

    fn guard(&self, held: Held) -> Guard<'_> {
        Guard { host: self, held }
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait_timeout(state, CANCEL_CHECK)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    /// Чим би не скінчилося чекання, наступний у черзі має рушити.
    fn leave_queue(&self, ticket: u64) {
        let mut state = lock(&self.state);
        state.queue.retain(|&other| other != ticket);
        drop(state);
        self.changed.notify_all();
    }
}

/// Чи змінює відкриту колекцію крок, який змінює на диску ці шляхи.
fn changes(open: Option<&Arc<Collection>>, paths: &[&str], links: &mut Links) -> Result<bool> {
    open.map_or(Ok(false), |open| open.place().is_changed_by(paths, links))
}
