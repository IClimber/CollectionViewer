//! Прокрутка сама собою із заміром: скільки тривав кожен кадр і скільки плиток на екрані
//! ще стояли без мініатюри.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use gtk::glib;
use gtk::prelude::*;

use crate::tile::Tile;

const LENGTH: Duration = Duration::from_secs(5);
const JUMPS: u32 = 10;

#[derive(Default)]
struct Frames {
    /// Коли почався кожен кадр, мікросекунди.
    times: Vec<i64>,
    visible: usize,
    empty: usize,
}

/// Прокручує `grid` зі сталою швидкістю (пікселів за секунду) і віддає звіт.
///
/// `None` — вікно закрили посеред заміру.
pub async fn run(grid: &gtk::GridView, speed: f64) -> Option<String> {
    let adjustment = grid.vadjustment().expect("сітка у прокрутці");
    let clock = grid.frame_clock()?;
    let frames = Rc::new(RefCell::new(Frames::default()));
    adjustment.set_value(0.0);

    // Плитки рахуються одразу після малювання: до наступного кадру мініатюра ще може
    // прийти, але на екрані її в цьому кадрі не було.
    let painted = clock.connect_after_paint({
        let (grid, frames) = (grid.downgrade(), Rc::clone(&frames));
        move |clock| {
            let Some(grid) = grid.upgrade() else {
                return;
            };
            let mut frames = frames.borrow_mut();
            frames.times.push(clock.frame_time());
            for (tile, _) in lists::on_screen::<Tile>(&grid) {
                frames.visible += 1;
                frames.empty += usize::from(!tile.is_loaded());
            }
        }
    });
    let scrolled = each_frame(grid, move |_, elapsed| {
        adjustment.set_value(elapsed.as_secs_f64() * speed);
        elapsed >= LENGTH
    })
    .await;
    clock.disconnect(painted);
    scrolled.map(|_| frames.borrow().report(speed))
}

/// Стрибає в різні місця списку; віддає, за скільки там з'явилися всі видимі мініатюри.
pub async fn jumps(grid: &gtk::GridView) -> Option<String> {
    let adjustment = grid.vadjustment().expect("сітка у прокрутці");
    let mut waits = Vec::new();
    for step in 1..=JUMPS {
        adjustment.set_value(adjustment.upper() * f64::from(step) / f64::from(JUMPS + 1));
        let wait = each_frame(grid, |grid, elapsed| {
            // У першому кадрі після стрибка сітка ще показує старі плитки.
            let mut tiles = lists::on_screen::<Tile>(grid).peekable();
            !elapsed.is_zero() && tiles.peek().is_some() && tiles.all(|(tile, _)| tile.is_settled())
        })
        .await?;
        waits.push(wait.as_secs_f64() * 1000.0);
    }
    waits.sort_by(f64::total_cmp);
    Some(format!(
        "стрибок: усі видимі мініатюри за {:.0} мс, найдовше {:.0}",
        waits[waits.len() / 2],
        waits[waits.len() - 1],
    ))
}

/// Кличе `step` перед кожним кадром, доки він не віддасть `true`; віддає, скільки минуло.
async fn each_frame(
    grid: &gtk::GridView,
    step: impl Fn(&gtk::GridView, Duration) -> bool + 'static,
) -> Option<Duration> {
    let (done, finished) = oneshot::channel();
    let done = Cell::new(Some(done));
    let started = Cell::new(None);
    grid.add_tick_callback(move |grid, clock| {
        let now = clock.frame_time();
        let start = started.get().unwrap_or(now);
        started.set(Some(start));
        let elapsed = Duration::from_micros((now - start).unsigned_abs());
        if !step(grid, elapsed) {
            return glib::ControlFlow::Continue;
        }
        if let Some(done) = done.take() {
            let _ = done.send(elapsed);
        }
        glib::ControlFlow::Break
    });
    finished.await.ok()
}

impl Frames {
    fn report(&self, speed: f64) -> String {
        let mut lengths: Vec<f64> = self
            .times
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) as f64 / 1000.0)
            .collect();
        lengths.sort_by(f64::total_cmp);
        let count = lengths.len();
        let total: f64 = lengths.iter().sum();
        format!(
            "{speed:.0} пікселів/с: {:.0} кадрів/с, звичайний кадр {:.1} мс, 99% не довші за {:.1}, \
             найдовший {:.1}; без мініатюри {:.1}% плиток",
            count as f64 * 1000.0 / total,
            lengths[count / 2],
            lengths[count * 99 / 100],
            lengths[count - 1],
            self.empty as f64 * 100.0 / self.visible.max(1) as f64,
        )
    }
}
