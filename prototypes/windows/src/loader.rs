//! Завантаження мініатюр у фоні: першою — та, що найближче до середини екрана.
//!
//! Сітка прив'язує плитки із запасом, у кілька разів більше, ніж видно, і згори вниз. Тож
//! ані порядок прохань, ані зворотний до нього не годиться: спершу вантажилися б невидимі.
//! Прохання скасовується само: сітка відв'язала плитку, отримувач зник, потік його пропускає.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use futures_channel::oneshot;
use gtk::gdk;

const THREADS: usize = 4;

struct Request {
    position: u32,
    path: PathBuf,
    reply: oneshot::Sender<gdk::Texture>,
}

#[derive(Default)]
struct Pending {
    requests: Vec<Request>,
    /// Номер плитки посередині екрана.
    centre: u32,
}

#[derive(Default)]
struct Queue {
    pending: Mutex<Pending>,
    added: Condvar,
}

/// Один на всю програму: його потоки живуть до її кінця.
#[derive(Clone)]
pub struct Loader(Arc<Queue>);

impl Loader {
    /// `delay` додається до кожного файла: так виглядає повільний диск.
    pub fn start(delay: Duration) -> Self {
        let queue = Arc::new(Queue::default());
        for _ in 0..THREADS {
            let queue = Arc::clone(&queue);
            std::thread::spawn(move || {
                loop {
                    let request = queue.take();
                    std::thread::sleep(delay);
                    // Файл не прочитався — отримувач побачить, що відповіді не буде.
                    if let Ok(texture) = gdk::Texture::from_filename(&request.path) {
                        let _ = request.reply.send(texture);
                    }
                }
            });
        }
        Self(queue)
    }

    pub fn load(&self, position: u32, path: PathBuf) -> oneshot::Receiver<gdk::Texture> {
        self.0.add(position, path)
    }

    /// Яка плитка тепер посередині екрана.
    pub fn look_at(&self, centre: u32) {
        self.0.pending.lock().expect("потоки не впали").centre = centre;
    }
}

impl Queue {
    fn add(&self, position: u32, path: PathBuf) -> oneshot::Receiver<gdk::Texture> {
        let (reply, texture) = oneshot::channel();
        let mut pending = self.pending.lock().expect("потоки не впали");
        pending.requests.push(Request {
            position,
            path,
            reply,
        });
        self.added.notify_one();
        texture
    }

    /// Найближче до середини екрана прохання, яке ще комусь потрібне.
    fn take(&self) -> Request {
        let mut pending = self.pending.lock().expect("потоки не впали");
        loop {
            let Pending { requests, centre } = &mut *pending;
            requests.retain(|request| !request.reply.is_canceled());
            let nearest =
                (0..requests.len()).min_by_key(|&index| requests[index].position.abs_diff(*centre));
            if let Some(nearest) = nearest {
                return requests.swap_remove(nearest);
            }
            pending = self.added.wait(pending).expect("потоки не впали");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_in_the_middle_of_the_screen_come_first() {
        let queue = Queue::default();
        let mut wanted: Vec<_> = (0..200)
            .map(|position| queue.add(position, PathBuf::new()))
            .collect();
        queue.pending.lock().unwrap().centre = 10;
        assert_eq!(queue.take().position, 10);

        // Плитку 9 відв'язали, далі екран перейшов на 150.
        drop(wanted.remove(9));
        assert_eq!(queue.take().position, 11);
        queue.pending.lock().unwrap().centre = 150;
        assert_eq!(queue.take().position, 150);
    }
}
