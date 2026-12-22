//! Вікно пошуку в колекції: за назвою, тегами, людьми, схожою картинкою чи обличчям.
//!
//! Вікно не заступає головного: після пошуку воно лишається, щоб змінити щось і шукати далі.

mod sample;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use cv_core::name::tags::try_normalize_tag;
use gtk::prelude::*;
use gtk::{gdk, glib};

use super::Dialog;
use super::fields::{is_whole_collection, scope_choice};
use crate::files::paths_in;
use crate::files::search::{Person, Query};
use crate::tokens::SPACE_3;
use crate::widgets::{Choice, TagField, TextField, labelled, primary_button};
use sample::SampleCard;
pub use sample::{CollectionSamples, Samples};

const WIDTH: i32 = 480;
/// Висота без поля людей.
const HEIGHT: i32 = 760;

/// Перемикачі й повзунки вікна: воно відкривається з такими, якими вони були востаннє.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchOptions {
    /// Шукати за обличчями на зразку, а не за схожістю на нього самого.
    pub by_face: bool,
    /// На скільки бітів може відрізнятися перцептивний хеш.
    pub max_distance: u32,
    /// Наскільки схожими мають бути обличчя.
    pub strictness: u8,
    /// Уся колекція, а не поточна тека з підтеками.
    pub whole_collection: bool,
}

/// Серед чого можна вибирати.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// Усі теги колекції.
    pub tags: Vec<String>,
    /// Усі люди з іменем.
    pub persons: Vec<Person>,
}

/// Відкрите вікно пошуку.
#[derive(Debug)]
pub struct SearchWindow {
    dialog: Dialog,
    name: TextField,
    tags: TagField,
    persons: TagField,
    persons_field: gtk::Box,
    sample: Rc<SampleCard>,
    scope: Choice,
    /// Усі люди з іменем.
    known: RefCell<Vec<Person>>,
}

impl SearchWindow {
    /// Відкриває вікно, прив'язане до `parent`. Кожна зміна перемикачів і повзунків
    /// віддається в `remember`, а запит — у `search`, разом із тим, чи шукати в усій колекції.
    /// Де саме шукати, знає той, хто відкрив вікно: поруч із ним можна перейти в іншу теку.
    #[must_use]
    pub fn open(
        parent: &gtk::Window,
        known: Known,
        options: SearchOptions,
        samples: Arc<dyn Samples>,
        remember: impl Fn(SearchOptions) + 'static,
        search: impl Fn(Query, bool) + 'static,
    ) -> Rc<Self> {
        let dialog = Dialog::new(parent, "Search");
        dialog.window().set_default_size(WIDTH, HEIGHT);
        let name = TextField::new("File or folder name");
        name.input().set_activates_default(true);
        let tags = TagField::new("Select tags…");
        let persons = TagField::new("People in the photo…");
        let persons_field = labelled("People", &persons);
        persons_field.set_visible(false);
        let sample = SampleCard::new(samples, options);
        let scope = scope_choice(options.whole_collection);

        let body = dialog.body();
        body.append(&labelled("Name", &name));
        body.append(&labelled("Tags", &tags));
        body.append(&persons_field);
        body.append(sample.widget());
        body.append(&labelled("Search in", &scope));
        dialog.add_cancel("Cancel");
        let start = primary_button("Search");
        dialog.add_default(&start);

        let window = Rc::new(Self {
            dialog,
            name,
            tags,
            persons,
            persons_field,
            sample,
            scope,
            known: RefCell::default(),
        });
        window.update(known);
        window.connect(&start, remember, search);
        window.dialog.window().present();
        window.name.input().grab_focus();
        window
    }

    fn connect(
        self: &Rc<Self>,
        start: &gtk::Button,
        remember: impl Fn(SearchOptions) + 'static,
        search: impl Fn(Query, bool) + 'static,
    ) {
        start.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.tags.accept_typed();
                window.persons.accept_typed();
                search(window.query(), window.options().whole_collection);
            }
        ));
        let remember = Rc::new(remember);
        self.sample.connect_options_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            remember,
            move || remember(window.options())
        ));
        self.scope.connect_selected_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| remember(window.options())
        ));
        self.sample.connect_ready_changed(glib::clone!(
            #[weak]
            start,
            move |is_ready| start.set_sensitive(is_ready)
        ));

        // Раніше за поля: файл чи зображення з буфера стає зразком, а текст вставляється в поле.
        let paste = gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>v"),
            Some(gtk::CallbackAction::new(glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |widget, _| window.sample.paste(&widget.clipboard())
            ))),
        );
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_propagation_phase(gtk::PropagationPhase::Capture);
        shortcuts.add_shortcut(paste);
        self.window().add_controller(shortcuts);

        let accept = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        accept.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |_, files, _, _| {
                window.sample.take_files(&paths_in(Ok(files.clone())));
                true
            }
        ));
        self.window().add_controller(accept);
    }

    /// Саме вікно.
    #[must_use]
    pub fn window(&self) -> &gtk::Window {
        self.dialog.window()
    }

    /// Пошук відкрили знову: теги й люди — нинішні, а введене лишається.
    pub fn update(&self, known: Known) {
        self.tags.set_options(&known.tags);
        let names: Vec<_> = known
            .persons
            .iter()
            .filter_map(|person| person.name.clone())
            .collect();
        self.persons.set_options(&names);
        // Вибране ім'я лишається, навіть якщо такої людини вже немає: тоді видно, чому нічого не
        // знайдено, а не шукається мовчки щось ширше.
        self.show_persons(!names.is_empty() || !self.persons.chosen().is_empty());
        self.known.replace(known.persons);
    }

    /// Доки нікого не названо, поля людей немає, і вікно на нього нижче.
    fn show_persons(&self, is_shown: bool) {
        if self.persons_field.get_visible() == is_shown {
            return;
        }
        let window = self.window();
        let (width, height) = if window.is_mapped() {
            (window.width(), window.height())
        } else {
            window.default_size()
        };
        // Схований віджет розмірів не має. Ховається поле порожнім, тож і зріст його той самий.
        self.persons_field.set_visible(true);
        let (_, field, ..) = self
            .persons_field
            .measure(gtk::Orientation::Vertical, width);
        self.persons_field.set_visible(is_shown);
        let field = field + SPACE_3;
        let height = if is_shown {
            height + field
        } else {
            height - field
        };
        window.set_default_size(width, height);
    }

    /// Звідки беруться зразки: наступному вікну не доведеться завантажувати моделі знову.
    #[must_use]
    pub fn samples(&self) -> Arc<dyn Samples> {
        self.sample.samples()
    }

    /// Робить зразком цей файл.
    pub fn set_sample(self: &Rc<Self>, path: &str) {
        self.sample.take_files(&[path.to_owned()]);
    }

    fn options(&self) -> SearchOptions {
        SearchOptions {
            whole_collection: is_whole_collection(&self.scope),
            ..self.sample.options()
        }
    }

    fn query(&self) -> Query {
        let mut tags = Vec::new();
        for typed in self.tags.chosen() {
            // Тег, якого не може бути, лишається умовою: за ним нічого не знайдеться, а без нього
            // знайшлося б зайве.
            let tag = try_normalize_tag(&typed).unwrap_or_else(|| typed.trim().to_owned());
            if !tag.is_empty() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        let known = self.known.borrow();
        let persons = self.persons.chosen();
        let persons = persons.iter().map(|chosen| {
            let name = chosen.trim();
            let person = known.iter().find(|person| {
                let known = person.name.as_deref().unwrap_or_default();
                known.to_lowercase() == name.to_lowercase()
            });
            person.cloned().unwrap_or_else(|| Person::unknown(name))
        });
        Query {
            name: self.name.text(),
            tags,
            persons: persons.collect(),
            like: self.sample.like(),
            ..Query::default()
        }
    }
}
