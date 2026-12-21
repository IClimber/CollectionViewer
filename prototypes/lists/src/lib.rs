//! Проба: великі списки на `gio::ListModel` і тести віджетів без екрана.
//!
//! Модель тримає звичайні структури Rust, а об'єкт GTK для рядка створюється лише тоді,
//! коли GTK готує для нього віджет.

pub mod tiles;

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

/// Рядок списку так, як його тримає модель: без жодного GObject.
#[derive(Debug, Clone)]
pub struct RowData {
    /// Назва файла.
    pub name: String,
    /// Розмір у байтах.
    pub size: u64,
}

mod imp {
    use std::cell::RefCell;

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    /// Обгортка рядка для GTK: живе, доки в неї є віджет.
    #[derive(Default)]
    pub struct Row {
        pub name: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Row {
        const NAME: &'static str = "CvPrototypeRow";
        type Type = super::Row;
    }

    impl ObjectImpl for Row {}

    /// Модель поверх `Vec<RowData>`, вона ж і модель виділення.
    ///
    /// `GtkMultiSelection` не підходить для мільйонів: на кожен виділений рядок вона
    /// створює й тримає об'єкт. Тут виділення — лише множина позицій.
    pub struct RowModel {
        pub rows: RefCell<Vec<super::RowData>>,
        pub selected: gtk::Bitset,
    }

    impl Default for RowModel {
        fn default() -> Self {
            Self {
                rows: RefCell::default(),
                selected: gtk::Bitset::new_empty(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RowModel {
        const NAME: &'static str = "CvPrototypeRowModel";
        type Type = super::RowModel;
        type Interfaces = (gtk::gio::ListModel, gtk::SelectionModel);
    }

    impl ObjectImpl for RowModel {}

    impl ListModelImpl for RowModel {
        fn item_type(&self) -> glib::Type {
            super::Row::static_type()
        }

        fn n_items(&self) -> u32 {
            u32::try_from(self.rows.borrow().len()).unwrap_or(u32::MAX)
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            let rows = self.rows.borrow();
            let data = rows.get(usize::try_from(position).ok()?)?;
            Some(super::Row::new(&data.name).upcast())
        }
    }

    // Решту дій («виділити все», «один рядок», «проміжок») GTK зводить до `set_selection`.
    impl SelectionModelImpl for RowModel {
        fn is_selected(&self, position: u32) -> bool {
            self.selected.contains(position)
        }

        fn selection_in_range(&self, position: u32, n_items: u32) -> gtk::Bitset {
            let range = gtk::Bitset::new_range(position, n_items);
            range.intersect(&self.selected);
            range
        }

        fn set_selection(&self, selected: &gtk::Bitset, mask: &gtk::Bitset) -> bool {
            // Лише те, що справді змінюється: `difference` у GTK симетрична.
            let changed = selected.copy();
            changed.difference(&self.selected);
            changed.intersect(mask);
            changed.intersect(&gtk::Bitset::new_range(0, self.n_items()));
            if !changed.is_empty() {
                self.selected.difference(&changed);
                let (first, last) = (changed.minimum(), changed.maximum());
                self.obj().selection_changed(first, last - first + 1);
            }
            true
        }
    }
}

glib::wrapper! {
    /// Обгортка рядка для GTK.
    pub struct Row(ObjectSubclass<imp::Row>);
}

impl Row {
    fn new(name: &str) -> Self {
        let row: Self = glib::Object::new();
        row.imp().name.replace(name.to_owned());
        row
    }

    /// Назва рядка.
    #[must_use]
    pub fn name(&self) -> String {
        self.imp().name.borrow().clone()
    }
}

glib::wrapper! {
    /// Список рядків для `GridView` і `ListView`.
    pub struct RowModel(ObjectSubclass<imp::RowModel>) @implements gio::ListModel, gtk::SelectionModel;
}

impl Default for RowModel {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RowModel {
    /// Модель з цими рядками.
    #[must_use]
    pub fn new(rows: Vec<RowData>) -> Self {
        let model = Self::default();
        model.imp().rows.replace(rows);
        model
    }

    /// Ставить `rows` на місце `removed` рядків від `position`; виділення решти лишається
    /// на своїх рядках.
    ///
    /// Сигналів два: «прибрано» і «додано». На один спільний GTK перебирає всі нові рядки,
    /// шукаючи серед них показані досі, і на мільйонах це секунди. Кадр між сигналами не
    /// малюється, тож проміжного стану не видно.
    ///
    /// Прибрані рядки звільняються в іншому потоці: мільйони назв — це помітна пауза.
    pub fn splice(&self, position: u32, removed: u32, rows: Vec<RowData>) {
        let imp = self.imp();
        let start = position as usize;
        let added = u32::try_from(rows.len()).unwrap_or(u32::MAX);

        let old: Vec<_> = if removed == self.n_items() {
            imp.rows.take()
        } else {
            let end = start + removed as usize;
            imp.rows.borrow_mut().drain(start..end).collect()
        };
        imp.selected.splice(position, removed, 0);
        self.items_changed(position, removed, 0);
        if old.len() > 1000 {
            std::thread::spawn(move || drop(old));
        }

        if imp.rows.borrow().is_empty() {
            imp.rows.replace(rows);
        } else {
            imp.rows.borrow_mut().splice(start..start, rows);
        }
        imp.selected.splice(position, 0, added);
        self.items_changed(position, 0, added);
    }

    /// Заміняє весь список; виділення скидається.
    pub fn replace(&self, rows: Vec<RowData>) {
        self.splice(0, self.n_items(), rows);
    }
}

/// Фабрика рядків: напис із назвою, за потреби — розміром із плитку.
#[must_use]
pub fn row_factory(tile: Option<i32>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        // `Inscription`, а не `Label`: її розмір не залежить від тексту, тож прокрутка не
        // тягне за собою нову розкладку.
        let label = gtk::Inscription::new(None);
        label.set_text_overflow(gtk::InscriptionOverflow::EllipsizeEnd);
        if let Some(size) = tile {
            label.set_size_request(size, size);
        }
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let Some(row) = item.item().and_downcast::<Row>()
            && let Some(label) = item.child().and_downcast::<gtk::Inscription>()
        {
            label.set_text(Some(&row.name()));
        }
    });
    factory
}

/// Показана плитка чи рядок: що написано й де стоїть.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Лівий край у вигляді.
    pub x: i32,
    /// Верхній край у вигляді.
    pub y: i32,
    /// Ширина.
    pub width: i32,
    /// Назва.
    pub name: String,
}

/// Прямі діти віджета: у вигляду це віджети рядків, які GTK справді створив.
pub fn children(widget: &impl IsA<gtk::Widget>) -> impl Iterator<Item = gtk::Widget> {
    std::iter::successors(widget.as_ref().first_child(), gtk::Widget::next_sibling)
}

/// Вміст рядків, які зараз хоч частково на екрані, і де він стоїть у вигляді.
pub fn on_screen<W: IsA<gtk::Widget>>(
    view: &impl IsA<gtk::Widget>,
) -> impl Iterator<Item = (W, gtk::graphene::Rect)> {
    let view = view.as_ref();
    children(view)
        .filter(gtk::Widget::is_child_visible)
        .filter_map(|child| {
            let content = child.first_child().and_downcast::<W>()?;
            let bounds = content.compute_bounds(view)?;
            let on_screen = bounds.y() + bounds.height() > 0.0 && bounds.y() < view.height() as f32;
            on_screen.then_some((content, bounds))
        })
}

/// Що вигляд показує зараз, зверху вниз і зліва направо.
#[must_use]
pub fn shown(view: &impl IsA<gtk::Widget>) -> Vec<Shown> {
    let mut shown: Vec<_> = on_screen::<gtk::Inscription>(view)
        .map(|(label, bounds)| Shown {
            x: bounds.x().round() as i32,
            y: bounds.y().round() as i32,
            width: label.width(),
            name: label.text().unwrap_or_default().to_string(),
        })
        .collect();
    shown.sort_by_key(|tile| (tile.y, tile.x));
    shown
}

/// Відкриває вікно 1120×720 з прокруткою навколо `child` і чекає, доки воно намалюється.
///
/// # Panics
///
/// Якщо запущено не через `prototypes/headless.sh`.
#[must_use]
pub fn open_window(child: &impl IsA<gtk::Widget>) -> gtk::Window {
    require_headless();
    let window = gtk::Window::builder()
        .default_width(1120)
        .default_height(720)
        .child(&gtk::ScrolledWindow::builder().child(child).build())
        .build();
    window.present();
    settle(&window);
    window
}

/// Не дає пробі відкрити вікна на екрані користувача.
///
/// # Panics
///
/// Якщо запущено не через `prototypes/headless.sh`.
pub fn require_headless() {
    assert!(
        std::env::var_os("CV_HEADLESS").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none(),
        "вікна проби відкриваються лише через prototypes/headless.sh"
    );
}

/// Показує в сітці іншу теку, від самого початку.
///
/// Порядок тут важливий. Без `scroll_to` перед заміною вгорі лишається зсув від старого
/// місця. А вигляд, якому дали повну модель ще до першого кадру, після першого далекого
/// стрибка смугою прокрутки порожній, тож спершу вікно, тоді рядки.
pub fn show_folder(grid: &gtk::GridView, model: &RowModel, rows: Vec<RowData>) {
    if model.n_items() > 0 {
        grid.scroll_to(0, gtk::ListScrollFlags::NONE, None);
    }
    model.replace(rows);
}

/// Чекає, доки вікно справді розкладеться й намалюється.
///
/// Розкладка в GTK іде не одразу, а в наступному кадрі, тож «черга подій порожня» ще не
/// означає «готово».
pub fn settle(widget: &impl IsA<gtk::Widget>) {
    for _ in 0..3 {
        gtk::test_widget_wait_for_draw(widget);
    }
}

/// Крутить цикл GTK, доки не справдиться умова, але не довше двох секунд.
///
/// Для того, що GTK робить із затримкою: наприклад, кнопка, натиснута з клавіатури,
/// спершу 250 мс стоїть натиснутою й лише тоді спрацьовує.
pub fn wait_until(condition: impl Fn() -> bool) -> bool {
    let expired = Rc::new(Cell::new(false));
    let timer = glib::timeout_add_local_once(std::time::Duration::from_secs(2), {
        let expired = Rc::clone(&expired);
        move || expired.set(true)
    });
    let context = glib::MainContext::default();
    while !condition() && !expired.get() {
        context.iteration(true);
    }
    if !expired.get() {
        timer.remove();
    }
    condition()
}

/// Стільки рядків: `name 000001` … — як у теці з фотографіями.
#[must_use]
pub fn sample_rows(count: usize) -> Vec<RowData> {
    (0..count)
        .map(|index| RowData {
            name: format!("PXL_2026{:04}_{index:06}.jpg", index % 1231),
            size: ((index as u64 * 7919) % 8_000_000) + 1,
        })
        .collect()
}
