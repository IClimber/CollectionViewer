//! Кроки файлової операції: замок колекції, журнал до зміни диска і звіт після неї.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cv_core::cancel::Cancel;

use crate::collection::Collection;
use crate::error::{Error, Result};
use crate::host::{Guard, Host};
use crate::journal::Pending;
use crate::place::{Links, Place};

/// Що показувати, доки крок чекає на іншу операцію.
pub const WAITING_MESSAGE: &str = "Waiting for another operation to finish…";

/// Скільки звітів щонайбільше записується разом.
pub const BATCH_SIZE: usize = 1000;
/// Скільки часу щонайбільше набирається пачка; довше інша операція на неї не чекає.
const BATCH_TIME: Duration = Duration::from_millis(500);
/// Скільки кроків наперед записується в журнал: кожен запис — це запис на диск.
pub const JOURNAL_CHUNK: usize = 1000;

/// Зміна, яку крок робить на диску. Повні шляхи.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Елемент з'являється: створений, розпакований, відновлений з кошика.
    Created(String),
    /// Елемент зникає: видалений або перенесений у кошик.
    Deleted(String),
    /// Елемент копіюється.
    Copied {
        /// Звідки.
        from: String,
        /// Куди.
        to: String,
    },
    /// Елемент перейменовується або переноситься.
    Moved {
        /// Звідки.
        from: String,
        /// Куди.
        to: String,
    },
}

impl Change {
    /// Що зміниться на диску. Оригінал копії лишається, як був.
    pub(crate) fn paths(&self) -> Vec<&str> {
        match self {
            Self::Created(path) | Self::Deleted(path) | Self::Copied { to: path, .. } => {
                vec![path]
            }
            Self::Moved { from, to } => vec![from, to],
        }
    }

    /// Елемент, з яким щось станеться: для копії й перенесення — на новому місці.
    fn target(&self) -> &str {
        match self {
            Self::Created(path)
            | Self::Deleted(path)
            | Self::Copied { to: path, .. }
            | Self::Moved { to: path, .. } => path,
        }
    }
}

/// Один крок операції.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPlan {
    /// Що він робить.
    pub change: Change,
    /// Чи може крок, перервавшись, змінити вміст теки частково: видалення, копіювання й
    /// перенесення на інший том — так, а перейменування чи створення або вдається, або ні.
    pub partly: bool,
}

/// Чим скінчився крок, що не зламався.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Диск змінено так, як було задумано.
    Done,
    /// На диску нічого не змінилось.
    Nothing,
}

/// Файлова операція як низка кроків.
///
/// Кожну зміну диска робить [`Operation::step`]: до неї крок чекає на свою чергу й записується
/// в журнал, а після неї потрапляє в індекс. Крок, що не вдався або не скінчився через паніку,
/// звіряє свої шляхи з диском.
///
/// Створені й видалені елементи записуються пачками, бо кожен запис — окрема транзакція з
/// записом на диск; пачка тримає замок до свого запису. Решта записується, коли операція
/// зникає, тож скасована теж повідомляє про все, що встигла. Якщо програма закриється посеред
/// пачки, її шляхи звіряться з диском за журналом під час наступного відкриття.
#[derive(Debug)]
pub struct Operation<'a> {
    host: &'a Host,
    steps: Vec<StepPlan>,
    /// Крок, що триває.
    current: Option<usize>,
    guard: Option<Guard<'a>>,
    guard_since: Instant,
    links: Links,
    journal: Option<Journaled>,
    // Ще не записане; шляхи — від кореня колекції.
    created: Vec<String>,
    deleted: Vec<String>,
    failed: Vec<Pending>,
    /// Щось так і не записалося: рядки операції лишаться в журналі до наступного відкриття.
    is_incomplete: bool,
}

/// Крок, що триває.
#[derive(Debug)]
pub struct Running<'o, 'a>(&'o mut Operation<'a>);

impl Running<'_, '_> {
    /// Елемент, що лежав там, де буде новий, уже видалено, або новий зараз стане на його місце.
    /// Казати про це треба до появи нового, і в базу це теж іде одразу: якщо далі крок
    /// зламається чи програма закриється, новий файл не має дістати мініатюру й обличчя
    /// старого.
    pub fn replaced(&mut self) {
        if let (Some(step), Some(collection)) = (self.0.current, self.0.collection()) {
            let target = self.0.steps[step].change.target().to_owned();
            self.0.report(&Change::Deleted(target));
            self.0.write_deleted(&collection);
        }
    }
}

/// Які кроки вже є в журналі і якої саме колекції: її могли закрити й відкрити знову.
#[derive(Debug)]
struct Journaled {
    collection: Arc<Collection>,
    /// Номер операції в журналі цієї колекції.
    operation: i64,
    steps: Range<usize>,
}

impl<'a> Operation<'a> {
    /// Операція з цих кроків; нічого ще не змінює.
    #[must_use]
    pub fn new(host: &'a Host, steps: Vec<StepPlan>) -> Self {
        Self {
            host,
            steps,
            current: None,
            guard: None,
            guard_since: Instant::now(),
            links: Links::default(),
            journal: None,
            created: Vec::new(),
            deleted: Vec::new(),
            failed: Vec::new(),
            is_incomplete: false,
        }
    }

    /// Операція з одного кроку.
    ///
    /// # Errors
    ///
    /// Те саме, що в [`Operation::step`].
    pub fn run<E: From<Error>>(
        host: &'a Host,
        plan: StepPlan,
        waiting: &mut dyn FnMut(bool),
        cancel: &Cancel,
        work: impl FnOnce(&mut Running<'_, 'a>) -> std::result::Result<Outcome, E>,
    ) -> std::result::Result<(), E> {
        Self::new(host, vec![plan])
            .step(0, waiting, cancel, work)
            .map(drop)
    }

    /// Виконує крок `step`: чекає на інші зміни колекції, записує крок у журнал, викликає
    /// `work`, який змінює диск, і записує зміну в індекс. `waiting` каже, коли чекання
    /// почалося (`true`) і скінчилося (`false`). Повертає те саме, що й `work`.
    ///
    /// # Errors
    ///
    /// Попросили зупинитися, або крок змінив би корінь відкритої колекції, теку над ним чи її
    /// службову теку: тоді `work` не викликано. Або помилка самого `work`: що він устиг
    /// змінити, невідомо, тож шляхи кроку звіряться з диском.
    ///
    /// # Panics
    ///
    /// Кроку з таким номером немає.
    pub fn step<E: From<Error>>(
        &mut self,
        step: usize,
        waiting: &mut dyn FnMut(bool),
        cancel: &Cancel,
        work: impl FnOnce(&mut Running<'_, 'a>) -> std::result::Result<Outcome, E>,
    ) -> std::result::Result<Outcome, E> {
        // Попередній крок запанікував, а паніку перехопили.
        self.fail();
        // Він міг змінити й посилання, за якими визначалися шляхи.
        self.links.clear();
        self.enter(step, waiting, cancel)?;
        self.current = Some(step);
        self.write_journal(step);

        let result = work(&mut Running(self));
        match &result {
            Ok(Outcome::Done) => self.report(&self.steps[step].change.clone()),
            Ok(Outcome::Nothing) => {}
            Err(_) => self.fail(),
        }
        self.current = None;
        self.write_if_ready();
        result
    }

    /// Чекає, доки крок зможе змінювати диск.
    fn enter(&mut self, step: usize, waiting: &mut dyn FnMut(bool), cancel: &Cancel) -> Result<()> {
        let paths = self.steps[step].change.paths();
        if let Some(collection) = self.guard.as_ref().and_then(Guard::collection)
            && collection.place().is_changed_by(&paths, &mut self.links)?
        {
            return Ok(());
        }
        // Крокові поза колекцією замок, який тримає пачка, ні до чого, а йти він може довго.
        self.flush();
        let paths = self.steps[step].change.paths();
        let entered = self
            .host
            .enter_step(&paths, &mut self.links, waiting, cancel)?;
        self.guard = Some(entered);
        self.guard_since = Instant::now();
        Ok(())
    }

    /// Зміна, яку вже зроблено на диску.
    fn report(&mut self, change: &Change) {
        let Some(collection) = self.collection() else {
            return;
        };
        let place = collection.place();
        // Звіти записуються в тому порядку, в якому змінювався диск.
        match change {
            Change::Created(path) => {
                self.write_deleted(&collection);
                self.created.extend(located(place, path, &mut self.links));
            }
            Change::Deleted(path) => {
                self.write_created(&collection);
                self.deleted.extend(located(place, path, &mut self.links));
            }
            Change::Copied { from, to } => {
                self.write_batch(&collection);
                if let Some(to) = located(place, to, &mut self.links) {
                    // Копіювання йде за посиланням: копія посилання — це вміст оригіналу, з
                    // його p_hash і обличчями.
                    let from = place.real_relative(from);
                    self.is_incomplete |= !collection.copied(from.as_deref(), &to);
                }
            }
            Change::Moved { from, to } => {
                self.write_batch(&collection);
                let from = located(place, from, &mut self.links);
                let to = located(place, to, &mut self.links);
                self.is_incomplete |= !collection.moved(from.as_deref(), to.as_deref());
            }
        }
    }

    /// Крок, що триває, не вдався: що він устиг змінити, невідомо.
    fn fail(&mut self) {
        if let (Some(step), Some(collection)) = (self.current.take(), self.collection()) {
            let plans = &self.steps[step..=step];
            self.failed
                .extend(pending(plans, collection.place(), &mut self.links));
        }
    }

    /// Якщо пачка набралася або записувати нічого, записує й відпускає замок.
    fn write_if_ready(&mut self) {
        let count = self.created.len() + self.deleted.len() + self.failed.len();
        if self.collection().is_none()
            || count == 0
            || count >= BATCH_SIZE
            || self.guard_since.elapsed() >= BATCH_TIME
        {
            self.flush();
        }
    }

    /// Колекція, яку змінює крок, що триває, чи пачка.
    fn collection(&self) -> Option<Arc<Collection>> {
        self.guard.as_ref()?.collection().cloned()
    }

    /// Записує все, що ще не записано, і відпускає замок.
    fn flush(&mut self) {
        if let Some(collection) = self.collection() {
            self.write_batch(&collection);
        }
        self.guard = None;
    }

    fn write_batch(&mut self, collection: &Collection) {
        self.write_deleted(collection);
        self.write_created(collection);
        self.is_incomplete |= !collection.reconcile(&std::mem::take(&mut self.failed));
    }

    fn write_deleted(&mut self, collection: &Collection) {
        self.is_incomplete |= !collection.deleted(&std::mem::take(&mut self.deleted));
    }

    fn write_created(&mut self, collection: &Collection) {
        self.is_incomplete |= !collection.created(&std::mem::take(&mut self.created));
    }

    /// Рядки попередніх кроків лишаються, доки операція не скінчиться: їхні зміни ще можуть
    /// чекати в пачці. Прибирає їх не окремий запис, а наступний запис журналу чи закриття.
    fn write_journal(&mut self, step: usize) {
        let Some(collection) = self.collection() else {
            return;
        };
        let known = self
            .journal
            .as_ref()
            .filter(|journal| Arc::ptr_eq(&journal.collection, &collection));
        if known.is_some_and(|journal| journal.steps.contains(&step)) {
            return;
        }
        let operation = known.map_or_else(
            || collection.journal().next_operation(),
            |journal| journal.operation,
        );

        let steps = step..self.steps.len().min(step + JOURNAL_CHUNK);
        let plans = &self.steps[steps.clone()];
        collection.record_pending(
            operation,
            &pending(plans, collection.place(), &mut self.links),
        );
        self.journal = Some(Journaled {
            collection,
            operation,
            steps,
        });
    }
}

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        // Крок, що не дійшов до кінця: помилка чи паніка.
        self.fail();
        self.flush();
        if let Some(journal) = self.journal.take()
            && !self.is_incomplete
        {
            journal.collection.journal().finish(journal.operation);
        }
    }
}

/// Шлях від кореня колекції. Чи можна його змінювати, перевірено перед кроком.
fn located(place: &Place, path: &str, links: &mut Links) -> Option<String> {
    place.locate(path, links).ok().flatten()
}

/// Що в колекції змінять ці кроки. Крок, який змінювати не можна, пропускається: його й не
/// буде.
fn pending(plans: &[StepPlan], place: &Place, links: &mut Links) -> Vec<Pending> {
    let mut pending = Vec::new();
    for plan in plans {
        for path in plan.change.paths() {
            if let Some(path) = located(place, path, links) {
                pending.push(Pending {
                    path,
                    partly: plan.partly,
                });
            }
        }
    }
    pending
}
