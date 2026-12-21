//! Проба: повна заміна великих списків.
//!
//! Міряє на `ListView` і `GridView`: першу появу списку, повну заміну, пересортування,
//! «виділити все», прокручування й пам'ять. Окремо каже, яку розкладку дає `GridView`:
//! чи лишаються плитки 216 і чи притиснуті вони ліворуч.
//!
//! Запуск: `xvfb-run -a cargo run --release -- [рядків]`.

use std::time::Instant;

use gtk::prelude::*;
use gtk::{Application, ApplicationWindow, Label, SignalListItemFactory, glib};
use lists::{RowModel, realized_children, sample_rows, settle};

/// Ширина плитки з дизайну.
const TILE: i32 = 216;
/// Проміжок між плитками з дизайну.
const GAP: i32 = 8;

fn main() -> glib::ExitCode {
    let counts: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|argument| argument.parse().ok())
        .collect();
    let counts = if counts.is_empty() {
        vec![100_000, 500_000]
    } else {
        counts
    };

    let application = Application::builder()
        .application_id("io.github.iclimber.CollectionViewer.Prototype.Lists")
        .build();

    application.connect_activate(move |application| {
        for &count in &counts {
            measure(application, count, false);
            measure(application, count, true);
        }
        report_tiles(application);
        application.quit();
    });

    application.run_with_args::<&str>(&[])
}

/// Один прогін: список на `count` рядків, сіткою або списком.
fn measure(application: &Application, count: usize, tiles: bool) {
    let model = RowModel::new();
    let factory = SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let label = Label::new(None);
        if tiles {
            label.set_width_request(TILE);
            label.set_height_request(TILE);
        }
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(row) = item.item().and_downcast::<lists::Row>() else {
            return;
        };
        if let Some(label) = item.child().and_downcast::<Label>() {
            label.set_label(&row.name());
        }
    });

    let selection = gtk::MultiSelection::new(Some(model.clone()));
    let view: gtk::Widget = if tiles {
        gtk::GridView::new(Some(selection.clone()), Some(factory)).upcast()
    } else {
        gtk::ListView::new(Some(selection.clone()), Some(factory)).upcast()
    };
    let scrolled = gtk::ScrolledWindow::builder().child(&view).build();
    let window = ApplicationWindow::builder()
        .application(application)
        .default_width(1120)
        .default_height(720)
        .child(&scrolled)
        .build();
    window.present();
    settle();

    let rows = sample_rows(count);
    let start = Instant::now();
    model.replace(rows);
    settle();
    let first_show = start.elapsed();

    let start = Instant::now();
    model.replace(sample_rows(count));
    settle();
    let replace = start.elapsed();

    let start = Instant::now();
    model.sort(true);
    settle();
    let sorting = start.elapsed();

    let start = Instant::now();
    selection.select_all();
    settle();
    let select_all = start.elapsed();

    let adjustment = scrolled.vadjustment();
    let start = Instant::now();
    for step in 1..=20 {
        adjustment.set_value(adjustment.upper() * f64::from(step) / 20.0);
        settle();
    }
    let scrolling = start.elapsed();

    println!(
        "{:>7} рядків, {}: поява {:>6.0} мс, заміна {:>6.0} мс, сортування {:>6.0} мс, \
         виділити все {:>5.0} мс, прокрутка {:>6.0} мс, віджетів {:>4}, пам'ять {:>5} МіБ",
        count,
        if tiles { "сітка " } else { "список" },
        first_show.as_secs_f64() * 1000.0,
        replace.as_secs_f64() * 1000.0,
        sorting.as_secs_f64() * 1000.0,
        select_all.as_secs_f64() * 1000.0,
        scrolling.as_secs_f64() * 1000.0,
        realized_children(&view),
        resident_megabytes(),
    );

    window.close();
    settle();
}

/// Що `GridView` робить із шириною плиток: лишає 216 чи розтягує.
fn report_tiles(application: &Application) {
    let model = RowModel::new();
    model.replace(sample_rows(200));

    let factory = SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let label = Label::new(None);
        label.set_width_request(TILE);
        label.set_height_request(TILE);
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, _| {});

    let selection = gtk::MultiSelection::new(Some(model.clone()));
    let grid = gtk::GridView::new(Some(selection), Some(factory));
    // Сітка всередині коробки, щоб її можна було не розтягувати на всю ширину.
    let holder = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    holder.append(&grid);
    let scrolled = gtk::ScrolledWindow::builder().child(&holder).build();
    let window = ApplicationWindow::builder()
        .application(application)
        .default_width(1120)
        .default_height(720)
        .child(&scrolled)
        .build();
    window.present();
    settle();

    for width in [1120, 1200, 1280] {
        window.set_size_request(width, 720);
        settle();
        describe_row(&grid, &format!("як є, вікно {width}"));

        // Скільки плиток поміститься й скільки місця вони займуть точно.
        let available = scrolled.width();
        let columns = ((available + GAP) / (TILE + GAP)).max(1);
        grid.set_max_columns(u32::try_from(columns).unwrap_or(1));
        grid.set_min_columns(u32::try_from(columns).unwrap_or(1));
        grid.set_hexpand(false);
        grid.set_halign(gtk::Align::Start);
        holder.set_halign(gtk::Align::Start);
        grid.set_width_request(columns * TILE + (columns - 1) * GAP);
        settle();
        describe_row(&grid, &format!("ширина під плитки, вікно {width}"));

        grid.set_width_request(-1);
        grid.set_halign(gtk::Align::Fill);
        holder.set_halign(gtk::Align::Fill);
        grid.set_hexpand(true);
        grid.set_min_columns(1);
        grid.set_max_columns(u32::MAX);
        settle();
    }

    window.close();
}

/// Друкує, де стоять плитки першого рядка сітки.
fn describe_row(grid: &gtk::GridView, name: &str) {
    let mut tiles: Vec<(i32, i32, i32)> = Vec::new();
    let mut child = grid.first_child();
    while let Some(current) = child {
        if current.width() > 0
            && let Some(bounds) = current.compute_bounds(grid)
        {
            tiles.push((
                bounds.y().round() as i32,
                bounds.x().round() as i32,
                current.width(),
            ));
        }
        child = current.next_sibling();
    }
    tiles.sort_unstable();

    let Some(&(top, _, _)) = tiles.first() else {
        println!("сітка, {name}: жодної плитки");
        return;
    };
    let first_row: Vec<(i32, i32)> = tiles
        .iter()
        .filter(|&&(y, _, _)| y == top)
        .map(|&(_, x, width)| (x, width))
        .collect();

    let gaps: Vec<i32> = first_row
        .windows(2)
        .map(|pair| pair[1].0 - (pair[0].0 + pair[0].1))
        .collect();
    println!(
        "сітка, {name}: у рядку {} плиток, ширина {:?}, лівий край {}, проміжки {:?}, ширина сітки {}",
        first_row.len(),
        first_row.iter().map(|&(_, w)| w).collect::<Vec<_>>(),
        first_row.first().map_or(0, |&(x, _)| x),
        gaps,
        grid.width()
    );
}

/// Скільки пам'яті процес тримає зараз.
fn resident_megabytes() -> u64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/statm") else {
        return 0;
    };
    text.split_whitespace()
        .nth(1)
        .and_then(|pages| pages.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4096 / (1024 * 1024))
}
