//! Модель списку файлів: звичайні структури Rust, а об'єкт GTK є лише в рядка, який показують.

use std::collections::HashSet;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::listing::Patch;
use super::{Details, Entry};

/// Більше прибраних рядків звільняє окремий потік: мільйони назв — це помітна пауза.
const FEW: usize = 1000;

/// Прибране розкидано більшою кількістю місць — список показується наново: кожне зсуває весь
/// його хвіст.
const MANY_PLACES: usize = 64;

/// Стільки нових рядків GTK перебирає непомітно.
const ADDED_AT_ONCE: usize = 1000;

/// Звільняє список, не затримуючи вікна.
fn discard(entries: Arc<Vec<Entry>>) {
    if entries.len() > FEW {
        std::thread::spawn(move || drop(entries));
    }
}

/// Номери рядків у множині, за зростанням.
pub(crate) fn positions(set: &gtk::Bitset) -> impl Iterator<Item = u32> {
    gtk::BitsetIter::init_first(set)
        .into_iter()
        .flat_map(|(rest, first)| std::iter::once(first).chain(rest))
}

mod imp {
    use std::cell::{OnceCell, RefCell};
    use std::sync::Arc;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gio, glib};

    use crate::files::Entry;

    #[derive(Debug, Default)]
    pub struct FileItem {
        pub(super) entry: OnceCell<Entry>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileItem {
        const NAME: &'static str = "CvFileItem";
        type Type = super::FileItem;
    }

    impl ObjectImpl for FileItem {}

    /// `GtkMultiSelection` не підходить для мільйонів: на кожен виділений рядок вона створює й
    /// тримає об'єкт. Тут виділення — лише множина позицій.
    #[derive(Debug)]
    pub struct FileModel {
        pub(super) entries: RefCell<Arc<Vec<Entry>>>,
        pub(super) selected: gtk::Bitset,
    }

    impl Default for FileModel {
        fn default() -> Self {
            Self {
                entries: RefCell::default(),
                selected: gtk::Bitset::new_empty(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileModel {
        const NAME: &'static str = "CvFileModel";
        type Type = super::FileModel;
        type Interfaces = (gio::ListModel, gtk::SelectionModel);
    }

    impl ObjectImpl for FileModel {
        fn dispose(&self) {
            super::discard(self.entries.take());
        }
    }

    impl ListModelImpl for FileModel {
        fn item_type(&self) -> glib::Type {
            super::FileItem::static_type()
        }

        fn n_items(&self) -> u32 {
            super::position(self.entries.borrow().len())
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            let entry = self.entries.borrow().get(position as usize)?.clone();
            let item: super::FileItem = glib::Object::new();
            let _ = item.imp().entry.set(entry);
            Some(item.upcast())
        }
    }

    // Решту дій («виділити все», «один рядок», «проміжок») GTK зводить до `set_selection`.
    impl SelectionModelImpl for FileModel {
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
    /// Рядок списку для GTK: живе, доки його показують.
    pub struct FileItem(ObjectSubclass<imp::FileItem>);
}

impl FileItem {
    /// Файл цього рядка.
    ///
    /// # Panics
    ///
    /// Ніколи: рядок створює лише модель, одразу з файлом.
    #[must_use]
    pub fn entry(&self) -> &Entry {
        #[allow(clippy::expect_used)]
        self.imp().entry.get().expect("the model sets the entry")
    }
}

glib::wrapper! {
    /// Файли у списку й те, які з них виділено.
    pub struct FileModel(ObjectSubclass<imp::FileModel>) @implements gio::ListModel, gtk::SelectionModel;
}

impl Default for FileModel {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// Номер рядка для GTK: більше за чотири мільярди їх не буває.
pub(crate) fn position(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

impl FileModel {
    /// Усі файли такими, які вони зараз.
    #[must_use]
    pub fn entries(&self) -> Arc<Vec<Entry>> {
        Arc::clone(&self.imp().entries.borrow())
    }

    /// Файл у цьому рядку.
    #[must_use]
    pub fn entry(&self, position: u32) -> Option<Entry> {
        self.imp().entries.borrow().get(position as usize).cloned()
    }

    /// Ставить `entries` на місце `removed` рядків від `position`; виділення решти лишається на
    /// своїх рядках, нові не виділено.
    ///
    /// Заміна кількох рядків — один сигнал: рядок, за який GTK тримає прокрутку, лишається на
    /// своєму місці. Усього списку чи багатьох рядків — два, «прибрано» і «додано»: на один
    /// спільний GTK перебирає всі нові рядки, шукаючи серед них показані досі, і на мільйонах це
    /// секунди. Кадр між сигналами не малюється, тож проміжного стану не видно.
    fn splice(&self, position: u32, removed: u32, entries: Vec<Entry>) {
        let imp = self.imp();
        let added = self::position(entries.len());
        let is_whole = removed == self.n_items();
        if removed == 0 && added == 0 {
            return;
        }
        if removed > 0 && added > 0 && (is_whole || entries.len() > ADDED_AT_ONCE) {
            self.splice(position, removed, Vec::new());
            self.splice(position, 0, entries);
            return;
        }

        let old = if is_whole {
            imp.entries.replace(Arc::new(entries))
        } else {
            let start = position as usize;
            let mut all = imp.entries.borrow_mut();
            let old = Arc::make_mut(&mut all).splice(start..start + removed as usize, entries);
            Arc::new(old.collect())
        };
        discard(old);
        imp.selected.splice(position, removed, added);
        self.items_changed(position, removed, added);
    }

    /// Показує інші файли; виділення скидається.
    pub fn replace(&self, entries: Vec<Entry>) {
        self.splice(0, self.n_items(), entries);
    }

    /// Додає файли в кінець.
    pub fn append(&self, entries: Vec<Entry>) {
        self.splice(self.n_items(), 0, entries);
    }

    /// Показує інші файли, лишаючи виділеними однойменні: це та сама тека, прочитана наново.
    pub fn replace_same(&self, entries: Vec<Entry>) {
        let (old, selected) = (self.entries(), self.selected_positions());
        self.replace(entries);
        if !selected.is_empty() {
            let selected: HashSet<&str> = positions(&selected)
                .filter_map(|position| old.get(position as usize))
                .map(Entry::name)
                .collect();
            self.select_where(|entry| selected.contains(entry.name()));
        }
        discard(old);
    }

    /// Показує новий вміст тієї самої теки, чіпаючи лише змінені рядки. Файл, який змінився, але
    /// лишився, хоч би й на іншому місці, виділення не втрачає.
    pub fn update(&self, patches: Vec<Patch>) {
        let selected: HashSet<Box<str>> = {
            let entries = self.imp().entries.borrow();
            let removed = patches.iter().flat_map(|patch| patch.removed.clone());
            removed
                .filter(|index| self.is_selected(position(*index)))
                .map(|index| entries[index].name().into())
                .collect()
        };
        // З кінця: попередні номери рядків від цього не зсуваються.
        for Patch { removed, added } in patches.into_iter().rev() {
            let start = position(removed.start);
            let still_selected: Vec<_> = (start..)
                .zip(&added)
                .filter(|(_, entry)| selected.contains(entry.name()))
                .map(|(position, _)| position)
                .collect();
            self.splice(start, position(removed.len()), added);
            self.add_to_selection(still_selected);
        }
    }

    /// Прибирає файли, для яких `is_gone`.
    pub fn remove(&self, mut is_gone: impl FnMut(&Entry) -> bool) {
        let gone: Vec<_> = {
            let entries = self.imp().entries.borrow();
            (0..)
                .zip(entries.iter())
                .filter(|(_, entry)| is_gone(entry))
                .map(|(position, _)| position)
                .collect()
        };
        // Сусідні — разом.
        let places: Vec<_> = gone
            .chunk_by(|left, right| left + 1 == *right)
            .map(|run| (run[0], position(run.len())))
            .collect();
        if places.len() <= MANY_PLACES {
            // З кінця: попередні номери рядків від цього не зсуваються.
            for (start, count) in places.into_iter().rev() {
                self.splice(start, count, Vec::new());
            }
            return;
        }

        let gone_positions = gtk::Bitset::new_empty();
        let selected = self.selected_positions();
        for (start, count) in places.into_iter().rev() {
            gone_positions.add_range(start, count);
            selected.splice(start, count, 0);
        }
        let (imp, count) = (self.imp(), self.n_items());
        let mut left = Arc::unwrap_or_clone(imp.entries.take());
        let mut position = 0;
        left.retain(|_| {
            position += 1;
            !gone_positions.contains(position - 1)
        });
        imp.selected.remove_all();
        self.items_changed(0, count, 0);
        self.splice(0, 0, left);
        self.set_selection(&selected, &gtk::Bitset::new_range(0, self.n_items()));
    }

    /// Замінює файли тими, які дає `replace`; рядки й виділення лишаються на своїх місцях.
    pub fn replace_where(&self, mut replace: impl FnMut(&Entry) -> Option<Entry>) {
        let replaced: Vec<_> = {
            let entries = self.imp().entries.borrow();
            (0..)
                .zip(entries.iter())
                .filter_map(|(position, entry)| Some((position, replace(entry)?)))
                .collect()
        };
        self.put(replaced);
    }

    /// Ставить ці файли на місце самих себе, якщо вони досі у своїх рядках: змінилися їхні дані.
    pub fn replace_rows(&self, mut changed: Vec<(u32, Entry)>) {
        changed.retain(|(position, new)| {
            self.entry(*position)
                .is_some_and(|old| old.is_at_same_path(new))
        });
        changed.sort_unstable_by_key(|(position, _)| *position);
        self.put(changed);
    }

    /// Ставить файли в ці рядки, номери яких ідуть за зростанням.
    fn put(&self, replaced: Vec<(u32, Entry)>) {
        let (Some((first, _)), Some((last, _))) = (replaced.first(), replaced.last()) else {
            return;
        };
        let (first, last, count) = (*first, *last, replaced.len());
        let positions: Vec<_> = replaced.iter().map(|(position, _)| *position).collect();
        {
            let mut entries = self.imp().entries.borrow_mut();
            let entries = Arc::make_mut(&mut entries);
            for (position, entry) in replaced {
                entries[position as usize] = entry;
            }
        }
        if count > MANY_PLACES {
            self.items_changed(first, last - first + 1, last - first + 1);
        } else {
            for position in positions {
                self.items_changed(position, 1, 1);
            }
        }
    }

    /// Запам'ятовує прочитані дані файла, якщо він досі в цьому рядку.
    pub fn set_details(&self, position: u32, of: &Entry, details: Details) {
        if let Some(entry) = self.imp().entries.borrow().get(position as usize)
            && entry.is_at_same_path(of)
        {
            entry.set_details(details);
        }
    }

    /// Номери виділених рядків.
    #[must_use]
    pub fn selected_positions(&self) -> gtk::Bitset {
        self.imp().selected.copy()
    }

    /// Скільки рядків виділено.
    #[must_use]
    pub fn selected_count(&self) -> u64 {
        self.imp().selected.size()
    }

    /// Виділені файли. Серед дублікатів файл може стояти в кількох групах — тут він один раз.
    #[must_use]
    pub fn selected_entries(&self) -> Vec<Entry> {
        let entries = self.imp().entries.borrow();
        let mut seen = HashSet::new();
        positions(&self.imp().selected)
            .filter_map(|position| entries.get(position as usize))
            .filter(|entry| seen.insert((entry.directory(), entry.name())))
            .cloned()
            .collect()
    }

    /// Виділяє файли, для яких `is_selected`, і лише їх.
    pub fn select_where(&self, is_selected: impl Fn(&Entry) -> bool) {
        let selected = gtk::Bitset::new_empty();
        for (position, entry) in (0..).zip(self.imp().entries.borrow().iter()) {
            if is_selected(entry) {
                selected.add(position);
            }
        }
        self.set_selection(&selected, &gtk::Bitset::new_range(0, self.n_items()));
    }

    /// Виділяє невиділене й навпаки.
    pub fn invert_selection(&self) {
        let all = gtk::Bitset::new_range(0, self.n_items());
        let selected = all.copy();
        selected.subtract(&self.imp().selected);
        self.set_selection(&selected, &all);
    }

    fn add_to_selection(&self, positions: Vec<u32>) {
        let added = gtk::Bitset::new_empty();
        for position in positions {
            added.add(position);
        }
        self.set_selection(&added, &added);
    }

    /// Де стоїть файл за цим шляхом.
    #[must_use]
    pub fn position_of(&self, path: &str) -> Option<u32> {
        let (directory, name) = (cv_core::path::parent(path), cv_core::path::file_name(path));
        let entries = self.imp().entries.borrow();
        let index = entries
            .iter()
            .position(|entry| entry.name() == name && entry.directory() == directory)?;
        Some(position(index))
    }
}
