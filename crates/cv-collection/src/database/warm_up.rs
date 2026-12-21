//! Прогрів бази: файл читається підряд у фоні.
//!
//! Перший запит на холодну читав би жорсткий диск уроздріб (пошук — до хвилини), а файл,
//! прочитаний підряд, за секунди опиняється в кеші ОС, звідки SQLite і бере сторінки.
//! Відкриття колекції на прогрів не чекає.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use cv_core::cancel::Cancel;

const CHUNK: usize = 4 * 1024 * 1024;

/// Прогрів, що йде або вже скінчився.
///
/// Знищувати лише після з'єднання з базою: закриття будь-якого дескриптора файла в Linux
/// знімає всі блокування POSIX, які процес на ньому тримає, — і блокування SQLite теж.
#[derive(Debug)]
pub(super) struct WarmUp {
    cancel: Arc<Cancel>,
    thread: Option<JoinHandle<()>>,
    /// Тримає дескриптор відкритим і після того, як потік дочитав.
    _file: Arc<File>,
}

impl WarmUp {
    /// `None` — файл не відкрився: база працює й без прогріву.
    pub(super) fn start(path: &Path) -> Option<Self> {
        let file = File::open(path)
            .inspect_err(|error| log::error!("Failed to warm up the collection database: {error}"))
            .ok()?;
        let file = Arc::new(file);
        let cancel = Arc::new(Cancel::new());
        let thread = std::thread::spawn({
            let (file, cancel) = (Arc::clone(&file), Arc::clone(&cancel));
            move || read_through(&file, &cancel)
        });
        Some(Self {
            cancel,
            thread: Some(thread),
            _file: file,
        })
    }
}

impl Drop for WarmUp {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            // Паніка потоку вже надрукована; закриттю бази вона не заважає.
            let _ = thread.join();
        }
    }
}

fn read_through(mut file: &File, cancel: &Cancel) {
    let start = Instant::now();
    let mut buffer = vec![0; CHUNK];
    let mut total = 0;
    while !cancel.is_cancelled() {
        match file.read(&mut buffer) {
            Ok(0) => {
                log::info!(
                    "Collection database warmed up: {} MiB in {} ms",
                    total / (1024 * 1024),
                    start.elapsed().as_millis()
                );
                return;
            }
            Ok(read) => total += read,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => {
                log::error!("Failed to warm up the collection database: {error}");
                return;
            }
        }
    }
}
