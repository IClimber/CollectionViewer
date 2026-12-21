//! Проба: повна заміна великих списків.
//!
//! Час рахується до кінця кадру, у якому зміна вже розкладена й намальована, а не до
//! повернення з виклику: розкладка в GTK іде в наступному кадрі.
//!
//! Запуск: `cargo run --release -- [рядків]`, на окремому екрані (див. `.cargo/config.toml`).

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Instant;

use gtk::glib;
use gtk::prelude::*;
use lists::tiles::{TILE, TileArea};
use lists::{RowModel, children, open_window, row_factory, sample_rows, settle, shown, wait_until};

fn main() {
    lists::require_headless();
    gtk::init().expect("GTK запускається");
    let mut counts: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|argument| argument.parse().ok())
        .collect();
    if counts.is_empty() {
        counts = vec![100_000, 1_000_000, 5_000_000];
    }
    for &count in &counts {
        measure(count, false);
        measure(count, true);
    }
    report_tiles(false);
    report_tiles(true);
}

/// Скільки мілісекунд минуло від зміни до намальованого кадру.
fn timed(window: &gtk::Window, change: impl FnOnce()) -> f64 {
    let finished = Rc::new(Cell::new(None));
    let clock = window.frame_clock().expect("вікно вже на екрані");
    let handler = clock.connect_after_paint({
        let finished = Rc::clone(&finished);
        move |_| finished.set(Some(Instant::now()))
    });

    let start = Instant::now();
    change();
    window.queue_draw();
    let end = loop {
        if let Some(end) = finished.get() {
            break end;
        }
        glib::MainContext::default().iteration(true);
    };
    clock.disconnect(handler);
    settle(window);
    (end - start).as_secs_f64() * 1000.0
}

/// Один прогін: список на `count` рядків, сіткою або списком.
fn measure(count: usize, tiles: bool) {
    let model = RowModel::new(sample_rows(count));
    let total = model.n_items();
    let (window, view, scroll_to): (_, gtk::Widget, Box<dyn Fn(u32)>) = if tiles {
        let grid = gtk::GridView::new(Some(model.clone()), Some(row_factory(Some(TILE))));
        let window = open_window(&TileArea::new(&grid));
        let view = grid.clone().upcast();
        let scroll = move |row| grid.scroll_to(row, gtk::ListScrollFlags::NONE, None);
        (window, view, Box::new(scroll))
    } else {
        let list = gtk::ListView::new(Some(model.clone()), Some(row_factory(None)));
        let window = open_window(&list);
        let view = list.clone().upcast();
        let scroll = move |row| list.scroll_to(row, gtk::ListScrollFlags::NONE, None);
        (window, view, Box::new(scroll))
    };

    let rows = sample_rows(count);
    let replace = timed(&window, || model.replace(rows));
    let select_all = timed(&window, || {
        model.select_all();
    });
    let select_half = timed(&window, || {
        model.select_range(total / 4, total / 2, true);
    });
    assert_eq!(model.selection().size(), u64::from(total / 2));
    let insert = timed(&window, || model.splice(0, 0, sample_rows(1)));

    let mut jumps: Vec<f64> = (1..=20)
        .map(|step| timed(&window, || scroll_to((total - 1) / 20 * step)))
        .collect();
    jumps.sort_by(f64::total_cmp);

    println!(
        "{count:>7}, {}: заміна {replace:>3.0} мс, виділити все {select_all:>3.0} мс, половину \
         {select_half:>3.0} мс, вставити рядок {insert:>3.0} мс, стрибок {:>3.0} мс (найдовший \
         {:>3.0}), віджетів {:>3}, видно {:>2}, пам'ять {} МіБ",
        if tiles { "сітка " } else { "список" },
        jumps[jumps.len() / 2],
        jumps[jumps.len() - 1],
        children(&view).count(),
        shown(&view).len(),
        resident_megabytes(),
    );
    window.destroy();
}

/// Де стоять плитки першого рядка на різній ширині вікна.
fn report_tiles(area: bool) {
    let model = RowModel::new(sample_rows(200));
    let grid = gtk::GridView::new(Some(model), Some(row_factory(Some(TILE))));
    let window = if area {
        open_window(&TileArea::new(&grid))
    } else {
        open_window(&grid)
    };

    for width in [1120, 1200, 1300, 1920, 700] {
        window.set_default_size(width, 720);
        assert!(wait_until(|| window.width() == width));
        settle(&window);
        let tiles = shown(&grid);
        let row: Vec<_> = tiles.iter().filter(|tile| tile.y == tiles[0].y).collect();
        let widths: BTreeSet<_> = row.iter().map(|tile| tile.width).collect();
        let gaps: BTreeSet<_> = row
            .windows(2)
            .map(|pair| pair[1].x - pair[0].x - pair[0].width)
            .collect();
        println!(
            "{}, вікно {width}: плиток {}, ширина {widths:?}, лівий край {}, проміжки {gaps:?}",
            if area { "TileArea" } else { "GridView" },
            row.len(),
            row[0].x,
        );
    }
    window.destroy();
}

/// Скільки пам'яті процес тримає зараз.
fn resident_megabytes() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4096 / (1024 * 1024))
}
