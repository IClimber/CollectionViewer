//! Проба: великі списки на `gio::ListModel` і тести віджетів без екрана.
//!
//! Модель тримає звичайні структури Rust, а об'єкт GTK для рядка створюється лише тоді,
//! коли рядок просять показати. Заміна всього списку — один сигнал `items_changed`.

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

    /// Обгортка рядка для GTK: живе рівно стільки, скільки видно на екрані.
    #[derive(Default)]
    pub struct Row {
        pub name: RefCell<String>,
        pub size: std::cell::Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Row {
        const NAME: &'static str = "CvPrototypeRow";
        type Type = super::Row;
    }

    impl ObjectImpl for Row {}

    /// Модель поверх `Vec<RowData>`.
    #[derive(Default)]
    pub struct RowModel {
        pub rows: RefCell<Vec<super::RowData>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RowModel {
        const NAME: &'static str = "CvPrototypeRowModel";
        type Type = super::RowModel;
        type Interfaces = (gtk::gio::ListModel,);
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
            Some(super::Row::new(&data.name, data.size).upcast())
        }
    }
}

glib::wrapper! {
    /// Обгортка рядка для GTK.
    pub struct Row(ObjectSubclass<imp::Row>);
}

impl Row {
    /// Новий рядок із назвою й розміром.
    #[must_use]
    pub fn new(name: &str, size: u64) -> Self {
        let row: Self = glib::Object::new();
        row.imp().name.replace(name.to_owned());
        row.imp().size.set(size);
        row
    }

    /// Назва рядка.
    #[must_use]
    pub fn name(&self) -> String {
        self.imp().name.borrow().clone()
    }

    /// Розмір рядка.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.imp().size.get()
    }
}

glib::wrapper! {
    /// Список рядків для `GridView` і `ListView`.
    pub struct RowModel(ObjectSubclass<imp::RowModel>) @implements gio::ListModel;
}

impl Default for RowModel {
    fn default() -> Self {
        Self::new()
    }
}

impl RowModel {
    /// Порожня модель.
    #[must_use]
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Скільки рядків зараз у моделі.
    #[must_use]
    pub fn len(&self) -> usize {
        self.imp().rows.borrow().len()
    }

    /// Чи модель порожня.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Заміняє весь список одним сигналом.
    pub fn replace(&self, rows: Vec<RowData>) {
        let was = u32::try_from(self.imp().rows.borrow().len()).unwrap_or(u32::MAX);
        let now = u32::try_from(rows.len()).unwrap_or(u32::MAX);
        self.imp().rows.replace(rows);
        self.items_changed(0, was, now);
    }

    /// Упорядковує рядки за назвою або за розміром; список не перестворюється.
    pub fn sort(&self, by_size: bool) {
        {
            let mut rows = self.imp().rows.borrow_mut();
            if by_size {
                rows.sort_by(|left, right| {
                    right
                        .size
                        .cmp(&left.size)
                        .then_with(|| left.name.cmp(&right.name))
                });
            } else {
                rows.sort_by(|left, right| left.name.cmp(&right.name));
            }
        }
        let count = u32::try_from(self.len()).unwrap_or(u32::MAX);
        self.items_changed(0, count, count);
    }

    /// Назва рядка з моделі, без створення об'єкта GTK.
    #[must_use]
    pub fn name_at(&self, position: usize) -> Option<String> {
        self.imp()
            .rows
            .borrow()
            .get(position)
            .map(|row| row.name.clone())
    }
}

/// Скільки рядків зробив GTK насправді: прямі діти віджета.
#[must_use]
pub fn realized_children(widget: &impl IsA<gtk::Widget>) -> usize {
    let mut count = 0;
    let mut child = widget.as_ref().first_child();
    while let Some(current) = child {
        count += 1;
        child = current.next_sibling();
    }
    count
}

/// Крутить цикл GTK, доки є що робити: у тестах це заміняє очікування малювання.
pub fn settle() {
    let context = glib::MainContext::default();
    for _ in 0..5_000 {
        if !context.iteration(false) {
            break;
        }
    }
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
