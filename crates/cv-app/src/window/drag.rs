//! Перетягування файлів: зі списку, у список і на бічну панель.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use cv_core::path;
use cv_fileops::drop::{DropAction, Modifiers};
use cv_fileops::transfer::Transfer;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::MainWindow;
use super::clipboard::{has_image, paths_in};
use super::menus::popup;
use crate::dialogs::Reply;
use crate::widgets::entry::set_drop_target;
use crate::widgets::{point, show_text, spot};

/// Підказка — праворуч і нижче від вказівника, щоб він її не закривав.
const HINT_X: f64 = 16.0;
const HINT_Y: f64 = 20.0;

/// Куди можна кинути.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    /// Список: у теку під вказівником або у відкриту.
    Files,
    /// Місце на бічній панелі.
    Folder(String),
    /// Заголовок Quick Access: закріпити.
    Pin,
}

/// Що тягнуть.
#[derive(Debug, Clone)]
enum Load {
    Files(Arc<Vec<String>>),
    Image,
}

/// Чим закінчиться кидання тут.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Nothing,
    /// Ще з'ясовується.
    Unknown(Question),
    Transfer {
        directory: String,
        moves: bool,
    },
    SaveImage(String),
    Pin,
}

impl Outcome {
    fn hint(&self) -> String {
        match self {
            Self::Nothing | Self::Unknown(_) => String::new(),
            Self::Transfer { directory, moves } => {
                let verb = if *moves { "Move" } else { "Copy" };
                format!("{verb} to \"{}\"", path::file_name(directory))
            }
            Self::SaveImage(directory) => format!("Copy to \"{}\"", path::file_name(directory)),
            Self::Pin => "Pin to Quick Access".to_owned(),
        }
    }

    fn action(&self) -> gdk::DragAction {
        match self {
            Self::Nothing | Self::Unknown(_) => gdk::DragAction::empty(),
            Self::Transfer { moves: true, .. } => gdk::DragAction::MOVE,
            _ => gdk::DragAction::COPY,
        }
    }
}

/// Тека, у яку можуть кинути файли, і затиснуті клавіші.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Question {
    directory: String,
    modifiers: Modifiers,
}

/// Що станеться з файлами, кинутими в теку.
#[derive(Debug, Clone, Copy)]
struct Choices {
    /// За правилами програми.
    own: DropAction,
    /// Якщо система обере копіювання.
    copy: DropAction,
    /// Якщо система обере перенесення.
    moves: DropAction,
}

impl Choices {
    /// З'ясовує на диску, у своєму потоці: тягнути можуть і сотні тисяч файлів.
    ///
    /// Меню правої кнопки (`has_menu`) пропонує копію й там, де звичайне кидання не зробило б
    /// нічого: у тій самій теці.
    async fn read(sources: Arc<Vec<String>>, question: Question, has_menu: bool) -> Self {
        let choices = gio::spawn_blocking(move || {
            let [own, copy, moves] = [
                question.modifiers,
                Modifiers {
                    copy: true,
                    moves: false,
                },
                Modifiers {
                    copy: false,
                    moves: true,
                },
            ]
            .map(|modifiers| {
                DropAction::choose(sources.to_vec(), question.directory.clone(), modifiers)
            });
            if !has_menu {
                return Self { own, copy, moves };
            }
            let or_copy = [own, moves].map(|action| match action {
                DropAction::Nothing => copy,
                action => action,
            });
            Self {
                own: or_copy[0],
                copy,
                moves: or_copy[1],
            }
        });
        choices.await.unwrap_or(Self {
            own: DropAction::Nothing,
            copy: DropAction::Nothing,
            moves: DropAction::Nothing,
        })
    }

    /// Чим закінчиться кидання; `chosen` — що обрала система, якщо її вже спитали.
    ///
    /// На X11 клавіші видно у події, а на Wayland під час перетягування їх бачить лише система:
    /// вона й обирає дію, зважаючи на ту, яку просить програма.
    fn outcome(self, directory: &str, chosen: gdk::DragAction) -> Outcome {
        let action = match chosen {
            gdk::DragAction::COPY => self.copy,
            gdk::DragAction::MOVE => self.moves,
            _ => self.own,
        };
        match action {
            DropAction::Nothing => Outcome::Nothing,
            DropAction::Copy | DropAction::Move => Outcome::Transfer {
                directory: directory.to_owned(),
                moves: action == DropAction::Move,
            },
        }
    }

    /// Яку дію просити в системи. Перенести туди, де файли вже лежать, — нічого не зробити; але
    /// з Ctrl система ще може обрати копіювання, тож зовсім відмовлятися не можна.
    fn preferred(self) -> gdk::DragAction {
        match self.own {
            DropAction::Copy => gdk::DragAction::COPY,
            DropAction::Move | DropAction::Nothing => gdk::DragAction::MOVE,
        }
    }
}

/// Перетягування над однією з цілей.
#[derive(Debug, Default)]
struct Hovering {
    /// Чи вказівник досі над нею.
    is_inside: Cell<bool>,
    load: RefCell<Option<Load>>,
    /// Останнє, про що питали, і відповідь, коли вона вже є.
    question: RefCell<Option<Question>>,
    choices: Cell<Option<Choices>>,
    /// Чи система знає цю відповідь: доти її вибір стосується не цієї теки.
    is_told: Cell<bool>,
    highlighted: RefCell<Option<gtk::Widget>>,
}

impl Hovering {
    fn highlight(&self, widget: Option<gtk::Widget>) {
        if *self.highlighted.borrow() == widget {
            return;
        }
        if let Some(widget) = &widget {
            set_drop_target(widget, true);
        }
        if let Some(previous) = self.highlighted.replace(widget) {
            set_drop_target(&previous, false);
        }
    }

    fn clear(&self) {
        self.highlight(None);
        self.load.take();
        self.ask(None);
    }

    /// Вказівник пішов. Кидання приходить уже після цього, але в тій самій події.
    fn leave(this: &Rc<Self>) {
        this.is_inside.set(false);
        this.highlight(None);
        glib::idle_add_local_once(glib::clone!(
            #[strong]
            this,
            move || {
                if !this.is_inside.get() {
                    this.clear();
                }
            }
        ));
    }

    fn ask(&self, question: Option<Question>) {
        self.question.replace(question);
        self.choices.take();
        self.is_told.set(false);
    }
}

/// Де зараз вказівник.
struct Pointer<'a> {
    accept: &'a gtk::DropTargetAsync,
    drop: &'a gdk::Drop,
    target: &'a Target,
    x: f64,
    y: f64,
}

impl<'a> Pointer<'a> {
    fn new(
        accept: &'a gtk::DropTargetAsync,
        drop: &'a gdk::Drop,
        target: &'a Target,
        x: f64,
        y: f64,
    ) -> Self {
        Self {
            accept,
            drop,
            target,
            x,
            y,
        }
    }
}

impl MainWindow {
    pub(super) fn connect_drag(&self) {
        self.accept_drops(&self.layout().files.menu_parent(), Target::Files);
    }

    /// Приймає на віджеті файли й зображення.
    pub(super) fn accept_drops(&self, widget: &impl IsA<gtk::Widget>, target: Target) {
        let formats = gdk::ContentFormatsBuilder::new()
            .add_type(gdk::FileList::static_type())
            .add_type(gdk::Texture::static_type())
            .build();
        let accept =
            gtk::DropTargetAsync::new(Some(formats), gdk::DragAction::COPY | gdk::DragAction::MOVE);
        let hovering = Rc::new(Hovering::default());
        accept.connect_drag_enter(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            hovering,
            #[strong]
            target,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |accept, drop, x, y| {
                hovering.clear();
                hovering.is_inside.set(true);
                window.read_drop(drop, &hovering);
                let pointer = Pointer::new(accept, drop, &target, x, y);
                window.hover(&pointer, &hovering).1
            }
        ));
        accept.connect_drag_motion(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            hovering,
            #[strong]
            target,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |accept, drop, x, y| {
                let pointer = Pointer::new(accept, drop, &target, x, y);
                window.hover(&pointer, &hovering).1
            }
        ));
        accept.connect_drag_leave(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            hovering,
            move |_, _| {
                Hovering::leave(&hovering);
                show_text(&window.layout().drop_hint, "");
            }
        ));
        accept.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |accept, drop, x, y| {
                let pointer = Pointer::new(accept, drop, &target, x, y);
                let (outcome, _) = window.hover(&pointer, &hovering);
                show_text(&window.layout().drop_hint, "");
                let load = hovering.load.take();
                hovering.is_inside.set(false);
                hovering.clear();
                let Some(load) = load else {
                    return false;
                };
                if outcome == Outcome::Nothing {
                    return false;
                }
                let place = accept
                    .widget()
                    .and_then(|widget| widget.compute_point(&window, &point(x, y)));
                let drop = drop.clone();
                window.spawn(async move |window| {
                    window.finish_drop(&drop, load, outcome, place).await;
                });
                true
            }
        ));
        widget.add_controller(accept);
    }

    /// Дізнається, що тягнуть.
    fn read_drop(&self, drop: &gdk::Drop, hovering: &Rc<Hovering>) {
        let (drop, hovering) = (drop.clone(), Rc::clone(hovering));
        self.spawn(async move |_| {
            let files = drop
                .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                .await;
            let files = paths_in(files);
            // Браузер разом із зображенням дає його адресу: файла за нею на диску немає.
            let load = if !files.is_empty() {
                Some(Load::Files(Arc::new(files)))
            } else if has_image(&drop.formats()) {
                Some(Load::Image)
            } else {
                None
            };
            hovering.load.replace(load);
        });
    }

    /// Показує, що зробить кидання тут, і каже, яку дію просити в системи.
    fn hover(&self, pointer: &Pointer<'_>, hovering: &Rc<Hovering>) -> (Outcome, gdk::DragAction) {
        let widget = pointer.accept.widget();
        let (directory, highlighted) = match pointer.target {
            Target::Files => self
                .layout()
                .files
                .entry_under(pointer.x, pointer.y)
                .filter(|(entry, _)| entry.is_directory())
                .map_or_else(
                    || (self.directory(), None),
                    |(entry, cell)| (entry.path(), Some(cell)),
                ),
            Target::Folder(directory) => (directory.clone(), widget),
            Target::Pin => (String::new(), widget),
        };
        let nothing = (Outcome::Nothing, gdk::DragAction::empty());
        let load = hovering.load.borrow().clone();
        let (outcome, action) = match (load, pointer.target) {
            // Файлів закріплення не змінює.
            _ if self.is_searching() && *pointer.target != Target::Pin => nothing,
            // Ще читається: система має знати, що кинути сюди, можливо, можна.
            (None, _) => (Outcome::Nothing, gdk::DragAction::COPY),
            (Some(Load::Files(paths)), Target::Pin) if self.can_pin(&paths) => {
                (Outcome::Pin, gdk::DragAction::COPY)
            }
            (Some(_), Target::Pin) => nothing,
            (Some(Load::Image), _) => (Outcome::SaveImage(directory), gdk::DragAction::COPY),
            (Some(Load::Files(paths)), _) => {
                let held = pointer.accept.current_event_state();
                let question = Question {
                    directory,
                    modifiers: Modifiers {
                        copy: held.contains(gdk::ModifierType::CONTROL_MASK),
                        moves: held.contains(gdk::ModifierType::SHIFT_MASK),
                    },
                };
                if hovering.question.borrow().as_ref() != Some(&question) {
                    self.ask(pointer, hovering, &question, paths, highlighted.clone());
                }
                match hovering.choices.get() {
                    None => (Outcome::Unknown(question), gdk::DragAction::COPY),
                    Some(choices) => {
                        let chosen = if hovering.is_told.replace(true) {
                            pointer.drop.actions()
                        } else {
                            gdk::DragAction::empty()
                        };
                        let outcome = choices.outcome(&question.directory, chosen);
                        (outcome, choices.preferred())
                    }
                }
            }
        };
        self.show_outcome(pointer, hovering, &outcome, highlighted);
        (outcome, action)
    }

    /// З'ясовує, що кидання зробить у цій теці, і показує це, якщо вказівник досі над нею.
    fn ask(
        &self,
        pointer: &Pointer<'_>,
        hovering: &Rc<Hovering>,
        question: &Question,
        paths: Arc<Vec<String>>,
        highlighted: Option<gtk::Widget>,
    ) {
        hovering.ask(Some(question.clone()));
        let (accept, drop) = (pointer.accept.clone(), pointer.drop.clone());
        let (target, x, y) = (pointer.target.clone(), pointer.x, pointer.y);
        let (hovering, question) = (Rc::clone(hovering), question.clone());
        self.spawn(async move |window| {
            let choices = Choices::read(paths, question.clone(), window.is_right_drag()).await;
            if hovering.question.borrow().as_ref() != Some(&question) {
                return;
            }
            hovering.choices.set(Some(choices));
            if !hovering.is_inside.get() {
                return;
            }
            hovering.is_told.set(true);
            let outcome = choices.outcome(&question.directory, gdk::DragAction::empty());
            let pointer = Pointer::new(&accept, &drop, &target, x, y);
            window.show_outcome(&pointer, &hovering, &outcome, highlighted);
            drop.status(
                gdk::DragAction::COPY | gdk::DragAction::MOVE,
                choices.preferred(),
            );
        });
    }

    fn show_outcome(
        &self,
        pointer: &Pointer<'_>,
        hovering: &Hovering,
        outcome: &Outcome,
        highlighted: Option<gtk::Widget>,
    ) {
        // Доки не з'ясувалося, лишається те, що було.
        if matches!(outcome, Outcome::Unknown(_)) {
            return;
        }
        hovering.highlight(highlighted.filter(|_| *outcome != Outcome::Nothing));
        let widget = pointer.accept.widget();
        self.show_drop_hint(widget.as_ref(), outcome, pointer.x, pointer.y);
    }

    /// Підказка йде за вказівником, але не виходить за вікно.
    #[allow(clippy::cast_possible_truncation)]
    fn show_drop_hint(&self, widget: Option<&gtk::Widget>, outcome: &Outcome, x: f64, y: f64) {
        let layout = self.layout();
        let hint = &layout.drop_hint;
        show_text(hint, &outcome.hint());
        let place = widget.and_then(|widget| widget.compute_point(&layout.root, &point(x, y)));
        let (Some(place), true) = (place, hint.is_visible()) else {
            return;
        };
        let (_, size) = hint.preferred_size();
        let x = (f64::from(place.x()) + HINT_X) as i32;
        let y = (f64::from(place.y()) + HINT_Y) as i32;
        hint.set_margin_start(x.min(layout.root.width() - size.width()).max(0));
        hint.set_margin_top(y.min(layout.root.height() - size.height()).max(0));
    }

    /// Чи тягнуть звідси правою кнопкою: тоді питає меню.
    fn is_right_drag(&self) -> bool {
        self.layout().files.dragged_with() == Some(gdk::BUTTON_SECONDARY)
    }

    async fn finish_drop(
        &self,
        drop: &gdk::Drop,
        load: Load,
        outcome: Outcome,
        place: Option<gtk::graphene::Point>,
    ) {
        // Після відповіді системі перетягування скінчиться.
        let is_right = self.is_right_drag();
        let outcome = match (&load, outcome) {
            // Кинули раніше, ніж з'ясувалося, що це зробить.
            (Load::Files(paths), Outcome::Unknown(question)) => {
                let directory = question.directory.clone();
                let choices = Choices::read(Arc::clone(paths), question, is_right).await;
                choices.outcome(&directory, gdk::DragAction::empty())
            }
            (_, outcome) => outcome,
        };
        let action = outcome.action();
        match (load, outcome) {
            (Load::Files(paths), Outcome::Transfer { directory, moves }) => {
                drop.finish(action);
                let moves = if is_right {
                    self.ask_drop_action(moves, place).await
                } else {
                    Some(moves)
                };
                if let Some(moves) = moves {
                    let transfer = Transfer {
                        sources: Arc::unwrap_or_clone(paths),
                        directory,
                        moves,
                    };
                    let title = if moves { "Moving..." } else { "Copying..." };
                    self.transfer(transfer, title).await;
                }
            }
            (Load::Image, Outcome::SaveImage(directory)) => {
                let image = drop
                    .read_value_future(gdk::Texture::static_type(), glib::Priority::DEFAULT)
                    .await
                    .ok()
                    .and_then(|value| value.get::<gdk::Texture>().ok());
                drop.finish(action);
                match image {
                    Some(image) => self.save_image(directory, image, "Saving image...").await,
                    None => self.show_error("Could not read the dropped image.").await,
                }
            }
            (Load::Files(paths), Outcome::Pin) => {
                drop.finish(action);
                self.pin(&paths);
            }
            _ => drop.finish(gdk::DragAction::empty()),
        }
    }

    /// Після перетягування правою кнопкою питає, що зробити; типове — жирним.
    async fn ask_drop_action(
        &self,
        moves: bool,
        place: Option<gtk::graphene::Point>,
    ) -> Option<bool> {
        let (reply, answer) = Reply::channel();
        let (menu, choices) = (gio::Menu::new(), gio::Menu::new());
        let group = gio::SimpleActionGroup::new();
        for (name, text, answer) in [("copy", "Copy here", false), ("move", "Move here", true)] {
            let item = gio::MenuItem::new(Some(text), Some(&format!("drop.{name}")));
            if answer == moves {
                item.set_label(Some(&format!("<b>{text}</b>")));
                item.set_attribute_value("use-markup", Some(&true.to_variant()));
            }
            choices.append_item(&item);
            let action = gio::SimpleAction::new(name, None);
            let reply = reply.clone();
            action.connect_activate(move |_, _| reply.send(answer));
            group.add_action(&action);
        }
        menu.append_section(None, &choices);
        let cancel = gio::Menu::new();
        cancel.append(Some("Cancel"), Some("drop.cancel"));
        menu.append_section(None, &cancel);
        group.add_action(&gio::SimpleAction::new("cancel", None));

        let place = place.map(|place| spot(place.x().into(), place.y().into()));
        let popover = popup(&menu, self, place.as_ref());
        popover.insert_action_group("drop", Some(&group));
        // Закрите меню зникає разом зі своїми діями, і відповіді не буде.
        drop((group, popover, reply));
        answer.await.ok()
    }
}
