//! Проба: де з'являються вікна, прив'язані до головного й незалежні, і чи плавно
//! прокручуються справжні мініатюри.
//!
//! На екрані її запускає лише користувач, через `show.sh`. `cargo run -- <тека>` іде на
//! окремий Xvfb і лише перевіряє, що все працює.

mod loader;
mod scrolling;
mod tile;

use std::path::{Path, PathBuf};
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use lists::tiles::TileArea;
use lists::{Row, RowData, RowModel, settle, show_folder, wait_until};

use loader::Loader;
use tile::Tile;

/// Скільки плиток, якщо не сказано інакше: мініатюри повторюються по колу.
const TILES: usize = 1_000_000;
/// Прокрутка колесом, швидка прокрутка й протягування смуги, коли плитки лише миготять.
const SPEEDS: [f64; 3] = [1500.0, 12_000.0, 200_000.0];

/// Вікно програми: назва, розмір, скільки таких відкрити.
struct Kind {
    title: &'static str,
    width: i32,
    height: i32,
    count: usize,
}

static KINDS: [Kind; 3] = [
    Kind {
        title: "People",
        width: 1120,
        height: 720,
        count: 1,
    },
    Kind {
        title: "People in photo",
        width: 440,
        height: 600,
        count: 3,
    },
    Kind {
        title: "Properties",
        width: 460,
        height: 420,
        count: 1,
    },
];

static SETTINGS: Kind = Kind {
    title: "Settings",
    width: 800,
    height: 800,
    count: 1,
};

/// Як вікно пов'язане з головним.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Relation {
    Bound,
    Independent,
    Modal,
}

impl Relation {
    fn caption(self) -> &'static str {
        match self {
            Self::Bound => "Прив'язані:",
            Self::Independent => "Незалежні:",
            Self::Modal => "Модальне:",
        }
    }

    fn explanation(self) -> &'static str {
        match self {
            Self::Bound => "Прив'язане: з'являється над головним і завжди лежить поверх нього.",
            Self::Independent => {
                "Незалежне: місце вибирає система, головне вікно можна підняти над ним."
            }
            Self::Modal => "Модальне: головне вікно чекає, доки це закриють.",
        }
    }
}

/// Кнопка, що відкриває `kind.count` вікон.
struct Opener {
    button: gtk::Button,
    kind: &'static Kind,
    relation: Relation,
}

struct Main {
    window: gtk::Window,
    grid: gtk::GridView,
    model: RowModel,
    status: gtk::Label,
    openers: Vec<Opener>,
}

fn main() {
    let on_screen = std::env::var_os("CV_SHOW").is_some();
    if !on_screen {
        lists::require_headless();
    }
    let mut arguments = std::env::args().skip(1);
    let directory = PathBuf::from(arguments.next().expect("тека з мініатюрами"));
    let count = arguments
        .next()
        .map_or(TILES, |count| count.parse().expect("скільки плиток"));
    let delay = arguments
        .next()
        .map_or(0, |delay| delay.parse().expect("затримка на файл, мс"));

    gtk::init().expect("GTK запускається");
    let mut paths = Vec::new();
    collect_files(&directory, &mut paths);
    assert!(!paths.is_empty(), "у теці немає файлів");
    paths.sort();

    let main = open_main(&Loader::start(Duration::from_millis(delay)));
    settle(&main.window);
    let rows = (0..count).map(|i| RowData {
        name: paths[i % paths.len()].clone(),
        size: 0,
    });
    show_folder(&main.grid, &main.model, rows.collect());

    if on_screen {
        let main_loop = glib::MainLoop::new(None, false);
        main.window.connect_destroy({
            let main_loop = main_loop.clone();
            move |_| main_loop.quit()
        });
        main_loop.run();
    } else {
        check(&main);
    }
}

fn collect_files(directory: &Path, files: &mut Vec<String>) {
    for entry in std::fs::read_dir(directory).expect("тека читається") {
        let path = entry.expect("запис теки читається").path();
        if path.is_dir() {
            collect_files(&path, files);
        } else if let Some(path) = path.to_str() {
            files.push(path.to_owned());
        }
    }
}

fn open_main(loader: &Loader) -> Main {
    let model = RowModel::new(Vec::new());
    let grid = gtk::GridView::new(Some(model.clone()), Some(tile_factory(loader)));
    let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
    let window = gtk::Window::builder()
        .title("Головне вікно")
        .default_width(1200)
        .default_height(800)
        .build();

    let buttons = gtk::Grid::builder()
        .row_spacing(6)
        .column_spacing(6)
        .build();
    let rows = [
        (Relation::Bound, &KINDS[..]),
        (Relation::Independent, &KINDS[..]),
        (Relation::Modal, std::slice::from_ref(&SETTINGS)),
    ];
    let mut openers = Vec::new();
    for (row, (relation, kinds)) in rows.into_iter().enumerate() {
        let caption = gtk::Label::builder()
            .label(relation.caption())
            .xalign(0.0)
            .build();
        buttons.attach(&caption, 0, row as i32, 1, 1);
        for (column, kind) in kinds.iter().enumerate() {
            let button = gtk::Button::with_label(&match kind.count {
                1 => kind.title.to_owned(),
                count => format!("{} ×{count}", kind.title),
            });
            button.connect_clicked(move |button| {
                if let Some(parent) = button.root().and_downcast::<gtk::Window>() {
                    open(&parent, kind, relation);
                }
            });
            buttons.attach(&button, column as i32 + 1, row as i32, 1, 1);
            openers.push(Opener {
                button,
                kind,
                relation,
            });
        }
    }
    let scroll = gtk::Button::with_label("Прокрутити й заміряти");
    scroll.connect_clicked({
        let (grid, status) = (grid.clone(), status.clone());
        move |button| {
            let (grid, status, button) = (grid.clone(), status.clone(), button.clone());
            // Два заміри разом крутили б одну сітку.
            button.set_sensitive(false);
            glib::spawn_future_local(async move {
                measure(&grid, &status).await;
                button.set_sensitive(true);
            });
        }
    });
    buttons.attach(&scroll, 4, 0, 1, 1);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(8)
        .margin_end(8)
        .build();
    content.append(&buttons);
    content.append(&status);
    content.append(
        &gtk::ScrolledWindow::builder()
            .child(&TileArea::new(&grid))
            .vexpand(true)
            .build(),
    );
    window.set_child(Some(&content));
    follow_screen(&grid, loader);
    window.present();
    Main {
        window,
        grid,
        model,
        status,
        openers,
    }
}

/// Каже завантажувачу, яка плитка посередині екрана, щоразу як сітка зрушила.
fn follow_screen(grid: &gtk::GridView, loader: &Loader) {
    let adjustment = grid.vadjustment().expect("сітка у прокрутці");
    let grid = grid.downgrade();
    let loader = loader.clone();
    adjustment.connect_value_changed(move |adjustment| {
        let count = grid
            .upgrade()
            .and_then(|grid| grid.model())
            .map_or(0, |model| model.n_items());
        let middle = adjustment.value() + adjustment.page_size() / 2.0;
        loader.look_at((middle / adjustment.upper() * f64::from(count)) as u32);
    });
}

fn tile_factory(loader: &Loader) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&Tile::new()));
        }
    });
    let loader = loader.clone();
    factory.connect_bind(move |_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>()
            && let Some(row) = item.item().and_downcast::<Row>()
            && let Some(tile) = item.child().and_downcast::<Tile>()
        {
            tile.bind(&loader, item.position(), Path::new(&row.name()));
        }
    });
    factory.connect_unbind(|_, item| {
        if let Some(tile) = item
            .downcast_ref::<gtk::ListItem>()
            .and_then(|item| item.child())
            .and_downcast::<Tile>()
        {
            tile.unbind();
        }
    });
    factory
}

fn open(parent: &gtk::Window, kind: &Kind, relation: Relation) {
    for _ in 0..kind.count {
        let text = gtk::Label::builder()
            .label(relation.explanation())
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let window = gtk::Window::builder()
            .title(kind.title)
            .default_width(kind.width)
            .default_height(kind.height)
            .modal(relation == Relation::Modal)
            .child(&text)
            .build();
        if relation != Relation::Independent {
            window.set_transient_for(Some(parent));
            window.set_destroy_with_parent(true);
        }
        window.present();
    }
}

/// Заміряє стрибки, тоді прокрутку на кожній швидкості, і дописує звіти у `status`.
async fn measure(grid: &gtk::GridView, status: &gtk::Label) {
    let Some(report) = scrolling::jumps(grid).await else {
        return;
    };
    println!("{report}");
    let mut reports = vec![report];
    for speed in SPEEDS {
        let Some(report) = scrolling::run(grid, speed).await else {
            return;
        };
        println!("{report}");
        reports.push(report);
    }
    status.set_text(&reports.join("\n"));
}

/// Без екрана: мініатюри з'являються, кожна кнопка відкриває своє, прокрутка рахується.
fn check(main: &Main) {
    let loaded = wait_until(|| {
        let mut tiles = lists::on_screen::<Tile>(&main.grid).peekable();
        tiles.peek().is_some() && tiles.all(|(tile, _)| tile.is_loaded())
    });
    assert!(loaded, "мініатюри видимих плиток завантажилися");
    println!(
        "плиток {}, видно {}",
        main.model.n_items(),
        lists::on_screen::<Tile>(&main.grid).count()
    );

    for opener in &main.openers {
        let before = child_windows(&main.window);
        opener.button.emit_clicked();
        let after = child_windows(&main.window);
        let (bound, independent) = match opener.relation {
            Relation::Bound | Relation::Modal => (opener.kind.count, 0),
            Relation::Independent => (0, opener.kind.count),
        };
        assert_eq!(after, (before.0 + bound, before.1 + independent));
    }

    glib::MainContext::default().block_on(measure(&main.grid, &main.status));
    assert_eq!(main.status.text().lines().count(), SPEEDS.len() + 1);
    main.window.destroy();
}

/// Скільки відкрито вікон, прив'язаних до `main`, і скільки незалежних.
fn child_windows(main: &gtk::Window) -> (usize, usize) {
    let (bound, independent): (Vec<_>, Vec<_>) = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Window>().ok())
        .filter(|window| window != main)
        .partition(|window| window.transient_for().as_ref() == Some(main));
    (bound.len(), independent.len())
}
