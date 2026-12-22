//! Черга мініатюр, які треба показати.
//!
//! Мініатюри робляться у власних потоках, і першою — та, що найближче до середини екрана: список
//! готує плитки з великим запасом, тож порядок замовлень нічого не каже про те, що видно. Хто не
//! дочекався, той просто забуває про замовлення ([`Request`]), і коли мініатюра більше нікому не
//! потрібна, вона не робиться.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io;
use std::num::NonZero;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;

use futures_channel::oneshot;

use crate::host::Host;
use crate::{lock, media};

/// Скільки чекати на мініатюри, які ще робляться, коли черга зупиняється.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Хто робить мініатюри.
pub trait Source: Send + Sync + 'static {
    /// Мініатюра в тому вигляді, у якому її показують.
    type Thumbnail: Clone + Send + 'static;

    /// Робить мініатюру; `None` — не вдалося або файл її не має.
    fn make(&self, path: &str) -> Option<Self::Thumbnail>;

    /// Чи збережеться мініатюра на потім: тоді її варто зробити, навіть якщо ніхто вже не чекає.
    fn will_be_stored(&self, path: &str) -> bool;
}

/// Мініатюри файлів: з відкритої колекції або, поза нею, з самих файлів. `decode` робить із
/// вмісту файла мініатюри те, що показують.
#[derive(Debug)]
pub struct Files<D> {
    host: Arc<Host>,
    decode: D,
}

impl<D> Files<D> {
    /// Колекція щоразу береться та, що відкрита в `host`.
    pub fn new(host: Arc<Host>, decode: D) -> Self {
        Self { host, decode }
    }
}

impl<T, D> Source for Files<D>
where
    T: Clone + Send + 'static,
    D: Fn(Vec<u8>) -> Option<T> + Send + Sync + 'static,
{
    type Thumbnail = T;

    fn make(&self, path: &str) -> Option<T> {
        match media::thumbnail(self.host.collection().as_ref(), path) {
            Ok(thumbnail) => (self.decode)(thumbnail?),
            Err(error) => {
                log::warn!("Failed to make a thumbnail of \"{path}\": {error}");
                None
            }
        }
    }

    fn will_be_stored(&self, path: &str) -> bool {
        self.host.collection().is_some_and(|collection| {
            let path = collection.place().real_path(path);
            collection.thumbnail(&path).is_some() && !collection.has_thumbnail(&path)
        })
    }
}

/// Замовлена мініатюра. `None` — її не буде.
#[derive(Debug)]
pub struct Request<T>(oneshot::Receiver<Option<T>>);

impl<T> Future for Request<T> {
    type Output = Option<T>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        // Чергу зупинено — мініатюри теж не буде.
        Pin::new(&mut self.0)
            .poll(context)
            .map(|thumbnail| thumbnail.ok().flatten())
    }
}

/// Черга мініатюр.
pub struct Queue<S: Source>(Arc<Shared<S>>);

impl<S: Source> fmt::Debug for Queue<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Queue").finish_non_exhaustive()
    }
}

struct Shared<S: Source> {
    source: S,
    state: Mutex<State<S::Thumbnail>>,
    changed: Condvar,
}

struct State<T> {
    /// Замовлене, доки не зроблене.
    orders: HashMap<String, Order<T>>,
    /// Ніким уже не чекане й не розпочате.
    forgotten: HashSet<String>,
    /// Номер у списку того, що посередині екрана.
    centre: u32,
    is_stopped: bool,
    running: usize,
}

struct Order<T> {
    waiting: Vec<oneshot::Sender<Option<T>>>,
    /// Номер у списку, де файл показують.
    position: u32,
    is_started: bool,
}

impl<S: Source> Queue<S> {
    /// Черга, у якій мініатюри роблять `threads` потоків.
    ///
    /// # Errors
    ///
    /// Система не дала створити потік.
    pub fn new(source: S, threads: NonZero<usize>) -> io::Result<Self> {
        let queue = Self(Arc::new(Shared {
            source,
            state: Mutex::new(State {
                orders: HashMap::new(),
                forgotten: HashSet::new(),
                centre: 0,
                is_stopped: false,
                running: 0,
            }),
            changed: Condvar::new(),
        }));
        for _ in 0..threads.get() {
            let running = Running::new(&queue.0);
            thread::Builder::new()
                .name("thumbnails".to_owned())
                .spawn(move || running.0.work())?;
        }
        Ok(queue)
    }

    /// Замовляє мініатюру файла, який стоїть у списку під номером `position`. Поки вона робиться,
    /// усі, хто її просив, дістануть ту саму, а готова не запам'ятовується: файл міг змінитися.
    pub fn request(&self, path: &str, position: u32) -> Request<S::Thumbnail> {
        let (sender, receiver) = oneshot::channel();
        let mut state = lock(&self.0.state);
        state.forgotten.remove(path);
        let order = state
            .orders
            .entry(path.to_owned())
            .or_insert_with(|| Order::new(position));
        order.waiting.push(sender);
        order.position = position;
        drop(state);
        self.0.changed.notify_one();
        Request(receiver)
    }

    /// Каже, який номер списку тепер посередині екрана.
    pub fn look_at(&self, centre: u32) {
        lock(&self.0.state).centre = centre;
    }
}

impl<S: Source> Drop for Queue<S> {
    /// Чекає, хоч і недовго, на мініатюри, які ще робляться: під час виходу з програми
    /// бібліотека зображень не має бути посеред роботи.
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        state.is_stopped = true;
        state.orders.clear();
        state.forgotten.clear();
        self.0.changed.notify_all();
        let stopped = self
            .0
            .changed
            .wait_timeout_while(state, STOP_TIMEOUT, |state| state.running > 0);
        drop(stopped.unwrap_or_else(PoisonError::into_inner));
    }
}

/// Потік черги: рахується, доки працює, навіть якщо впаде.
struct Running<S: Source>(Arc<Shared<S>>);

impl<S: Source> Running<S> {
    fn new(shared: &Arc<Shared<S>>) -> Self {
        lock(&shared.state).running += 1;
        Self(Arc::clone(shared))
    }
}

impl<S: Source> Drop for Running<S> {
    fn drop(&mut self) {
        lock(&self.0.state).running -= 1;
        self.0.changed.notify_all();
    }
}

impl<S: Source> Shared<S> {
    fn work(&self) {
        while let Some(path) = self.next() {
            if self.is_needed(&path) {
                let thumbnail = self.source.make(&path);
                self.finish(&path, thumbnail.as_ref());
            }
        }
    }

    /// Файл, мініатюру якого робити далі; чекає, доки такий буде. `None` — чергу зупинено.
    fn next(&self) -> Option<String> {
        let mut state = lock(&self.state);
        while !state.is_stopped {
            if let Some(path) = state.start_nearest() {
                return Some(path);
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        None
    }

    /// Чи робити мініатюру; якщо ні, замовлення знімається.
    fn is_needed(&self, path: &str) -> bool {
        if lock(&self.state).is_awaited(path) || self.source.will_be_stored(path) {
            return true;
        }
        // Поки перевірявся диск, її могли замовити знову.
        let mut state = lock(&self.state);
        let is_awaited = state.is_awaited(path);
        if !is_awaited {
            state.orders.remove(path);
        }
        is_awaited
    }

    fn finish(&self, path: &str, thumbnail: Option<&S::Thumbnail>) {
        let order = lock(&self.state).orders.remove(path);
        for sender in order.into_iter().flat_map(|order| order.waiting) {
            // Хто не дочекався, тому вона не потрібна.
            let _ = sender.send(thumbnail.cloned());
        }
    }
}

impl<T> State<T> {
    /// Береться за найближче до середини екрана з того, чого чекають, а коли не чекають нічого —
    /// із забутого.
    fn start_nearest(&mut self) -> Option<String> {
        // Забуте відкладається, щоб не переглядати його щоразу: під час прокрутки його тисячі.
        let forgotten = self
            .orders
            .extract_if(|_, order| !order.is_started && !order.is_awaited());
        self.forgotten.extend(forgotten.map(|(path, _)| path));

        let centre = self.centre;
        let nearest = self
            .orders
            .iter_mut()
            .filter(|(_, order)| !order.is_started)
            .min_by_key(|(_, order)| order.position.abs_diff(centre));
        if let Some((path, order)) = nearest {
            order.is_started = true;
            return Some(path.clone());
        }
        let path = self.forgotten.iter().next()?.clone();
        self.forgotten.remove(&path);
        let mut order = Order::new(centre);
        order.is_started = true;
        self.orders.insert(path.clone(), order);
        Some(path)
    }

    fn is_awaited(&self, path: &str) -> bool {
        self.orders.get(path).is_some_and(Order::is_awaited)
    }
}

impl<T> Order<T> {
    fn new(position: u32) -> Self {
        Self {
            waiting: Vec::new(),
            position,
            is_started: false,
        }
    }

    fn is_awaited(&self) -> bool {
        self.waiting.iter().any(|sender| !sender.is_canceled())
    }
}
