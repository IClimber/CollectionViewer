//! Черга мініатюр, які треба показати.
//!
//! Мініатюри робляться у власних потоках, остання замовлена — першою: це те, що зараз на
//! екрані, а не прокручене раніше. Хто не дочекався, той просто забуває про замовлення
//! ([`Request`]), і коли мініатюра більше нікому не потрібна, вона не робиться.

use std::collections::HashMap;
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
    /// Файли, останній замовлений — у кінці. Замовлений знову лишається й нижче, де його вже
    /// пропустять.
    order: Vec<String>,
    /// Замовлене, доки не зроблене.
    orders: HashMap<String, Order<T>>,
    is_stopped: bool,
    running: usize,
}

struct Order<T> {
    waiting: Vec<oneshot::Sender<Option<T>>>,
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
                order: Vec::new(),
                orders: HashMap::new(),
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

    /// Замовляє мініатюру файла. Поки вона робиться, усі, хто її просив, дістануть ту саму, а
    /// готова не запам'ятовується: файл міг змінитися.
    pub fn request(&self, path: &str) -> Request<S::Thumbnail> {
        let (sender, receiver) = oneshot::channel();
        let mut state = lock(&self.0.state);
        let order = state
            .orders
            .entry(path.to_owned())
            .or_insert_with(|| Order {
                waiting: Vec::new(),
                is_started: false,
            });
        order.waiting.push(sender);
        if !order.is_started {
            state.order.push(path.to_owned());
            drop(state);
            self.0.changed.notify_one();
        }
        Request(receiver)
    }
}

impl<S: Source> Drop for Queue<S> {
    /// Чекає, хоч і недовго, на мініатюри, які ще робляться: під час виходу з програми
    /// бібліотека зображень не має бути посеред роботи.
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        state.is_stopped = true;
        state.order.clear();
        state.orders.clear();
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

    /// Файл, який замовили останнім; чекає, доки такий буде. `None` — чергу зупинено.
    fn next(&self) -> Option<String> {
        let mut state = lock(&self.state);
        while !state.is_stopped {
            let Some(path) = state.order.pop() else {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            if let Some(order) = state.orders.get_mut(&path)
                && !order.is_started
            {
                order.is_started = true;
                return Some(path);
            }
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
    fn is_awaited(&self, path: &str) -> bool {
        self.orders
            .get(path)
            .is_some_and(|order| order.waiting.iter().any(|sender| !sender.is_canceled()))
    }
}
