//! Черга мініатюр: у якому порядку, для кого й чи взагалі вони робляться.

#![allow(clippy::unwrap_used, missing_docs)]

use std::num::NonZero;
use std::sync::{Arc, Condvar, Mutex};

use cv_collection::host::Host;
use cv_collection::thumbnails::{Files, Queue, Request, Source};
use futures_executor::block_on;

mod common;
use common::app::{App, open};

/// Джерело, яке записує, що робило, і стоїть, доки заслінка зачинена.
#[derive(Clone, Default)]
struct Gated(Arc<Gate>);

#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    is_closed: bool,
    made: Vec<String>,
}

impl Source for Gated {
    /// Котра за ліком ця мініатюра.
    type Thumbnail = usize;

    fn make(&self, path: &str) -> Option<usize> {
        let mut state = self.0.state.lock().unwrap();
        state.made.push(path.to_owned());
        let number = state.made.len();
        self.0.changed.notify_all();
        drop(
            self.0
                .changed
                .wait_while(state, |state| state.is_closed)
                .unwrap(),
        );
        Some(number)
    }

    fn will_be_stored(&self, path: &str) -> bool {
        path.starts_with("stored/")
    }
}

impl Gated {
    fn made(&self) -> Vec<String> {
        self.0.state.lock().unwrap().made.clone()
    }

    fn open(&self) {
        self.0.state.lock().unwrap().is_closed = false;
        self.0.changed.notify_all();
    }

    /// Черга, єдиний потік якої стоїть на файлі `block`.
    fn blocked(&self) -> (Queue<Self>, Request<usize>) {
        self.0.state.lock().unwrap().is_closed = true;
        let queue = Queue::new(self.clone(), NonZero::<usize>::MIN).unwrap();
        let block = queue.request("block", 0);
        let state = self.0.state.lock().unwrap();
        drop(
            self.0
                .changed
                .wait_while(state, |state| state.made.is_empty())
                .unwrap(),
        );
        (queue, block)
    }
}

#[test]
fn the_nearest_to_the_middle_of_the_screen_is_made_first() {
    let source = Gated::default();
    let (queue, _block) = source.blocked();
    let requests = [("a", 1), ("b", 5), ("c", 8), ("d", 20)]
        .map(|(path, position)| queue.request(path, position));
    queue.look_at(9);
    source.open();

    assert_eq!(requests.map(block_on), [Some(4), Some(3), Some(2), Some(5)]);
    assert_eq!(source.made(), ["block", "c", "b", "a", "d"]);
}

#[test]
fn a_repeated_request_moves_and_shares_the_thumbnail() {
    let source = Gated::default();
    let (queue, _block) = source.blocked();
    let requests =
        [("a", 7), ("b", 3), ("a", 1)].map(|(path, position)| queue.request(path, position));
    source.open();

    assert_eq!(requests.map(block_on), [Some(2), Some(3), Some(2)]);
    assert_eq!(source.made(), ["block", "a", "b"]);
}

#[test]
fn a_request_for_a_thumbnail_in_the_making_shares_it() {
    let source = Gated::default();
    let (queue, block) = source.blocked();
    let again = queue.request("block", 0);
    source.open();

    assert_eq!((block_on(block), block_on(again)), (Some(1), Some(1)));
}

#[test]
fn a_finished_thumbnail_is_not_remembered() {
    let source = Gated::default();
    let queue = Queue::new(source, NonZero::<usize>::MIN).unwrap();

    assert_eq!(block_on(queue.request("a", 0)), Some(1));
    assert_eq!(block_on(queue.request("a", 0)), Some(2));
}

#[test]
fn a_thumbnail_nobody_waits_for_is_made_only_to_be_stored() {
    let source = Gated::default();
    let (queue, _block) = source.blocked();
    let last = queue.request("last", 9);
    for path in ["forgotten", "stored/a"] {
        drop(queue.request(path, 0));
    }
    source.open();

    block_on(last);
    // Те, чого чекають, іде поперед забутого, а забуте замовлення не заважає новому.
    let _ = block_on(queue.request("stored/a", 0));
    assert_eq!(source.made()[..3], ["block", "last", "stored/a"]);
    let _ = block_on(queue.request("forgotten", 0));
    assert_eq!(source.made().last().unwrap(), "forgotten");
}

#[test]
fn a_stopped_queue_answers_that_there_will_be_no_thumbnail() {
    let source = Gated::default();
    let (queue, block) = source.blocked();
    let waiting = queue.request("a", 0);
    let gate = source.clone();
    // Черга чекає на той, що робиться.
    let stopping = std::thread::spawn(move || drop(queue));
    assert_eq!(block_on(waiting), None);
    assert_eq!(block_on(block), None);
    gate.open();
    stopping.join().unwrap();
    assert_eq!(source.made(), ["block"]);
}

#[test]
fn files_outside_the_collection_are_made_only_when_awaited() {
    let app = App::of(&["a.jpg"]);
    let host = Arc::new(Host::new());
    let files = Files::new(Arc::clone(&host), Some);
    assert!(!files.will_be_stored(&app.path("a.jpg")));

    open(&host, &app.path("")).unwrap();
    assert!(files.will_be_stored(&app.path("a.jpg")));
    assert!(!files.will_be_stored("/elsewhere/a.jpg"));

    // Мініатюра вже є: завантажувати її без потреби ні до чого.
    app.commit("a.jpg", "thumbnail", 1);
    assert!(!files.will_be_stored(&app.path("a.jpg")));
    assert_eq!(files.make(&app.path("a.jpg")).unwrap(), b"thumbnail");
    assert_eq!(files.make(&app.path("none.jpg")), None);
}
