use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use cv_app::dialogs::{self, InputRequest, Meanwhile, SHOW_DELAY};
use cv_app::widgets::{Choice, TagField, label};
use cv_core::cancel::Cancel;
use cv_core::name::check::InputCheck;
use cv_core::name::retag::TagChange;
use cv_core::progress::Progress;
use cv_core::settings::{DisplayMode, Settings, SortBy};
use cv_fileops::transfer::Conflict;
use gtk::glib;
use gtk::prelude::*;

use crate::screen::{
    Screen, all, button, descendants, dialog_of, find, key, pause, settle, wait_until, with_class,
};

/// Відкритий діалог і те, що він відповів.
struct Asked<T> {
    screen: Rc<Screen>,
    owner: gtk::Window,
    answer: Rc<RefCell<Option<T>>>,
}

impl<T: 'static> Asked<T> {
    fn ask<F: Future<Output = T> + 'static>(question: impl FnOnce(gtk::Window) -> F) -> Self {
        let screen = Screen::get();
        let owner = screen.show(&label("Owner", &[]));
        let answer = Rc::new(RefCell::new(None));
        let question = question(owner.clone());
        glib::spawn_future_local({
            let answer = Rc::clone(&answer);
            async move {
                let given = question.await;
                answer.replace(Some(given));
            }
        });
        Self {
            screen,
            owner,
            answer,
        }
    }

    /// Вікно діалогу, готове до введення.
    fn dialog(&self) -> gtk::Window {
        assert!(wait_until(|| self.find_dialog().is_some()), "діалогу немає");
        let dialog = self.find_dialog().unwrap();
        self.screen.focus(&dialog);
        dialog
    }

    fn find_dialog(&self) -> Option<gtk::Window> {
        dialog_of(&self.owner)
    }

    fn answered(&self) -> T {
        assert!(
            wait_until(|| self.answer.borrow().is_some()),
            "без відповіді"
        );
        assert!(self.find_dialog().is_none(), "діалог лишився відкритим");
        self.answer.take().unwrap()
    }
}

impl<T> Drop for Asked<T> {
    fn drop(&mut self) {
        self.owner.destroy();
    }
}

fn folder_name() -> Asked<Option<String>> {
    Asked::ask(|owner| async move {
        let request = InputRequest {
            title: "New Folder",
            label: "Folder name",
            text: "New Folder",
            selected: None,
            confirm: "Create",
            check: Some(Arc::new(|text| match text.trim() {
                "" => InputCheck::empty(),
                "Taken" => InputCheck::error("Taken."),
                ".hidden" => InputCheck::warning("Hidden."),
                _ => InputCheck::ok(),
            })),
        };
        dialogs::input(&owner, request).await
    })
}

fn input(dialog: &gtk::Window) -> gtk::Text {
    find(dialog)
}

fn explanation_label(dialog: &gtk::Window) -> gtk::Label {
    with_class(dialog, "input-message").downcast().unwrap()
}

fn explanation(dialog: &gtk::Window) -> glib::GString {
    explanation_label(dialog).label()
}

#[gtk::test]
fn input_takes_typing_right_after_opening() {
    let asked = Asked::ask(|owner| async move {
        let request = InputRequest {
            title: "New person",
            label: "Name of the person in this face:",
            text: "",
            selected: None,
            confirm: "Continue",
            check: None,
        };
        dialogs::input(&owner, request).await
    });
    let dialog = asked.dialog();
    // Рядок підказки, поле й кнопки: вікно заввишки з вміст.
    assert!(dialog.height() < 220, "{}", dialog.height());
    assert!(!button(&dialog, "Continue").is_sensitive());

    asked.screen.type_text("Ann");
    asked.screen.press(key::ENTER);

    assert_eq!(asked.answered().as_deref(), Some("Ann"));
}

#[gtk::test]
fn typing_replaces_the_offered_text() {
    let asked = folder_name();
    let dialog = asked.dialog();
    assert_eq!(input(&dialog).selection_bounds(), Some((0, 10)));

    asked.screen.type_text("Photos");
    asked.screen.press(key::ENTER);

    assert_eq!(asked.answered().as_deref(), Some("Photos"));
}

#[gtk::test]
fn offered_text_is_accepted_by_enter() {
    let asked = folder_name();
    asked.dialog();

    asked.screen.press(key::ENTER);

    assert_eq!(asked.answered().as_deref(), Some("New Folder"));
}

#[gtk::test]
fn refused_text_shows_why_and_cannot_be_confirmed() {
    let asked = folder_name();
    let dialog = asked.dialog();
    let create = button(&dialog, "Create");
    let height = dialog.height();

    asked.screen.type_text("Taken");
    assert!(wait_until(|| explanation(&dialog) == "Taken."));
    assert!(!create.is_sensitive());
    settle(&dialog);
    // Місце під пояснення є одразу: вікно не стрибає.
    assert_eq!(dialog.height(), height);
    asked.screen.press(key::ENTER);
    assert!(asked.answer.borrow().is_none());

    for _ in 0.."Taken".len() {
        asked.screen.press(key::BACKSPACE);
    }
    assert!(wait_until(|| explanation(&dialog).is_empty()));
    assert!(!create.is_sensitive());

    asked.screen.type_text(".hidden");
    assert!(wait_until(|| explanation(&dialog) == "Hidden."));
    assert!(create.is_sensitive());

    asked.screen.press(key::ESCAPE);
    assert_eq!(asked.answered(), None);
}

#[gtk::test]
fn what_cannot_be_a_tag_is_explained_and_the_rest_stays() {
    let old = vec!["sea".to_owned(), "sun".to_owned()];
    let asked = Asked::ask({
        let old = old.clone();
        |owner| async move { dialogs::tags(&owner, &[], old).await }
    });
    let dialog = asked.dialog();
    let done = button(&dialog, "Continue");
    let height = dialog.height();

    asked.screen.type_text("#two");
    assert!(explanation(&dialog).is_empty());
    asked.screen.type_text(" words");
    assert!(wait_until(|| !explanation(&dialog).is_empty()));
    assert_eq!(
        explanation(&dialog),
        "No spaces or # { } \\ / : * ? \" < > | in tags: \"#two words\""
    );
    assert!(!done.is_sensitive());
    settle(&dialog);
    assert_eq!(dialog.height(), height);
    assert!(!explanation_label(&dialog).layout().is_ellipsized());
    // Навіть підтверджене Enter-ом, воно нічого не забирає: теги на місці, його можна прибрати.
    asked.screen.press(key::ENTER);
    asked.screen.press(key::ENTER);
    let field: TagField = find(&dialog);
    assert_eq!(field.chosen(), ["sea", "sun", "#two words"]);
    assert!(asked.answer.borrow().is_none());

    asked.screen.press(key::BACKSPACE);
    assert!(wait_until(|| explanation(&dialog).is_empty()));
    asked.screen.type_text("Two");
    assert!(done.is_sensitive());
    asked.screen.click(&done);
    let typed = ["sea", "sun", "two"].map(str::to_owned);
    assert_eq!(asked.answered(), TagChange::between(&old, &typed).ok());
}

#[gtk::test]
fn a_wrong_tag_already_in_a_name_is_explained_at_once() {
    let asked =
        Asked::ask(|owner| async move { dialogs::tags(&owner, &[], vec!["a:b".to_owned()]).await });
    let dialog = asked.dialog();
    assert!(explanation(&dialog).ends_with("in tags: \"a:b\""));
    assert!(!button(&dialog, "Continue").is_sensitive());
}

#[gtk::test]
fn only_the_start_of_the_offered_text_is_selected() {
    let asked = Asked::ask(|owner| async move {
        let request = InputRequest {
            title: "New File",
            label: "File name",
            text: "New File.txt",
            selected: Some("New File".len()),
            confirm: "Create",
            check: None,
        };
        dialogs::input(&owner, request).await
    });
    asked.dialog();

    asked.screen.type_text("notes");
    asked.screen.press(key::ENTER);

    assert_eq!(asked.answered().as_deref(), Some("notes.txt"));
}

#[gtk::test]
fn password_is_not_shown() {
    let asked =
        Asked::ask(|owner| async move { dialogs::password(&owner, "Disk", "Password").await });
    let dialog = asked.dialog();
    assert!(!input(&dialog).property::<bool>("visibility"));

    asked.screen.type_text("secret");
    asked.screen.press(key::ENTER);

    assert_eq!(asked.answered().as_deref(), Some("secret"));
}

#[gtk::test]
fn question_is_answered_by_keys_and_buttons() {
    for (answer_with, expected) in [
        (Answer::Key(key::ENTER), true),
        (Answer::Key(key::ESCAPE), false),
        (Answer::Button("Yes"), true),
        (Answer::Button("No"), false),
    ] {
        let asked = Asked::ask(|owner| async move {
            dialogs::confirm(&owner, "Move to trash", "Move 3 items to the trash?").await
        });
        let dialog = asked.dialog();
        assert!(dialog.is_modal());

        match answer_with {
            Answer::Key(key) => asked.screen.press(key),
            Answer::Button(text) => asked.screen.click(&button(&dialog, text)),
        }

        assert_eq!(asked.answered(), expected);
    }
}

#[derive(Clone, Copy)]
enum Answer {
    Key(u32),
    Button(&'static str),
}

#[gtk::test]
fn closing_the_owner_ends_the_question() {
    let asked = Asked::ask(|owner| async move { dialogs::confirm(&owner, "Title", "Text").await });
    asked.dialog();

    asked.owner.destroy();

    assert!(!asked.answered());
}

#[gtk::test]
fn long_message_is_scrolled() {
    let asked = Asked::ask(|owner| async move {
        dialogs::info(&owner, "Errors", &"A line of the report\n".repeat(200)).await;
    });
    let dialog = asked.dialog();

    assert!(dialog.height() < 700, "{}", dialog.height());
    asked.screen.press(key::ENTER);

    asked.answered();
}

#[gtk::test]
fn quick_operation_shows_no_progress() {
    let asked = Asked::ask(|owner| async move {
        let (progress, cancel) = (Arc::new(Progress::default()), Arc::new(Cancel::default()));
        dialogs::with_progress(
            &owner,
            "Pasting…",
            Meanwhile::Work,
            &progress,
            &cancel,
            async {
                glib::timeout_future(SHOW_DELAY / 5).await;
                7
            },
        )
        .await
    });

    assert!(wait_until(|| asked.answer.borrow().is_some()));

    // Діалог не з'являється й потім.
    pause(SHOW_DELAY);
    assert_eq!(asked.answered(), 7);
}

#[gtk::test]
fn long_operation_shows_progress_and_is_cancelled() {
    let progress = Arc::new(Progress::default());
    let asked = Asked::ask({
        let progress = Arc::clone(&progress);
        |owner| async move {
            let cancel = Arc::new(Cancel::default());
            let stopped = async {
                while !cancel.is_cancelled() {
                    glib::timeout_future(Duration::from_millis(10)).await;
                }
                "stopped"
            };
            dialogs::with_progress(
                &owner,
                "Pasting…",
                Meanwhile::Work,
                &progress,
                &cancel,
                stopped,
            )
            .await
        }
    });
    progress.report(Some(0.25), "/photos/1.jpg");
    let dialog = asked.dialog();
    let bar = find::<gtk::ProgressBar>(&dialog);
    assert!((bar.fraction() - 0.25).abs() < 1e-6);

    progress.report(Some(0.5), "/photos/2.jpg");
    assert!(wait_until(|| (bar.fraction() - 0.5).abs() < 1e-6));

    asked.screen.click(&button(&dialog, "Cancel"));

    assert_eq!(asked.answered(), "stopped");
}

/// Операція, яка триває, доки її не скасують.
fn endless_operation() -> Asked<&'static str> {
    Asked::ask(|owner| async move {
        let (progress, cancel) = (Arc::new(Progress::default()), Arc::new(Cancel::default()));
        let stopped = async {
            while !cancel.is_cancelled() {
                glib::timeout_future(Duration::from_millis(10)).await;
            }
            "stopped"
        };
        dialogs::with_progress(
            &owner,
            "Pasting…",
            Meanwhile::Work,
            &progress,
            &cancel,
            stopped,
        )
        .await
    })
}

#[gtk::test]
fn closing_the_owner_cancels_the_operation() {
    let asked = endless_operation();
    asked.dialog();

    asked.owner.destroy();

    assert_eq!(asked.answered(), "stopped");
}

#[gtk::test]
fn closing_the_owner_before_the_progress_is_shown_cancels_the_operation() {
    let asked = endless_operation();
    pause(SHOW_DELAY / 5);

    asked.owner.destroy();

    assert_eq!(asked.answered(), "stopped");
}

#[gtk::test]
fn nothing_is_asked_after_the_owner_is_closed() {
    let asked = Asked::ask(|owner| async move {
        glib::timeout_future(Duration::from_millis(50)).await;
        dialogs::confirm(&owner, "Title", "Text").await
    });

    asked.owner.destroy();

    assert!(!asked.answered());
}

fn some_settings() -> Settings {
    Settings {
        display_mode: DisplayMode::IconView,
        sorting_mode: SortBy::Type,
        file_size_unit_limit: 1024,
        quick_access: vec!["/pinned".to_owned()],
        show_protected_files: true,
        ..Settings::defaults(&cv_desktop::programs::platform_defaults())
    }
}

/// Перемикач вигляду; перед ним — теми.
fn display_mode(dialog: &gtk::Window) -> Choice {
    all(dialog).remove(1)
}

fn settings_window(settings: &Settings) -> Asked<Option<Settings>> {
    let settings = settings.clone();
    Asked::ask(|owner| async move { dialogs::settings::edit(&owner, &settings, |_| {}).await })
}

#[gtk::test]
fn saving_untouched_settings_changes_nothing() {
    let settings = some_settings();
    let asked = settings_window(&settings);
    asked.dialog();
    asked.screen.press(key::ENTER);
    assert_eq!(asked.answered(), Some(settings));

    let asked = settings_window(&some_settings());
    asked.dialog();
    asked.screen.press(key::ESCAPE);
    assert_eq!(asked.answered(), None);
}

#[gtk::test]
fn chosen_settings_are_the_answer() {
    let settings = some_settings();
    let asked = settings_window(&settings);
    let dialog = asked.dialog();
    // Перше поле вікна — назва нового зображення; заборонене в назвах не пишеться.
    find::<gtk::Text>(&dialog).grab_focus();
    asked.screen.press_with(&[key::CTRL], u32::from('a'));
    asked.screen.type_text("a/b");
    let mode = display_mode(&dialog);
    assert_eq!(mode.selected(), 1);
    asked.screen.click(&mode.first_child().unwrap());
    let interval: gtk::SpinButton = find(&dialog);
    // Поле нижче видимого.
    let scroll = find::<gtk::ScrolledWindow>(&dialog).vadjustment();
    scroll.set_value(scroll.upper());
    let minus = with_class(&interval, "down");
    let plus = with_class(&interval, "up");
    asked.screen.click(&plus);
    asked.screen.click(&plus);
    asked.screen.click(&minus);
    asked.screen.click(&button(&dialog, "Save"));
    let expected = Settings {
        new_image_name: "ab".to_owned(),
        display_mode: DisplayMode::ListView,
        automatic_refresh_interval: settings.automatic_refresh_interval + 1,
        ..settings
    };
    assert_eq!(asked.answered(), Some(expected));
}

#[gtk::test]
fn reset_settings_are_shown_and_saved_only_by_the_button() {
    let settings = some_settings();
    let asked = settings_window(&settings);
    let dialog = asked.dialog();
    asked.screen.click(&button(&dialog, "Reset to defaults"));
    assert_eq!(display_mode(&dialog).selected(), 0);
    asked.screen.click(&button(&dialog, "Save"));
    let expected = Settings {
        // Цього у вікні немає.
        quick_access: settings.quick_access,
        show_protected_files: settings.show_protected_files,
        file_size_unit_limit: settings.file_size_unit_limit,
        ..Settings::defaults(&cv_desktop::programs::platform_defaults())
    };
    assert_eq!(asked.answered(), Some(expected));
}

#[gtk::test]
fn every_button_of_the_conflict_dialog_has_its_answer() {
    for (text, expected) in [
        ("Cancel", None),
        ("Skip", Some(Conflict::Skip)),
        ("Keep both", Some(Conflict::KeepBoth)),
        ("Replace", Some(Conflict::Replace)),
    ] {
        let asked = Asked::ask(|owner| async move {
            let names: Vec<_> = (1..=7).map(|index| format!("{index}.jpg")).collect();
            dialogs::conflict(&owner, "Trips", &names).await
        });
        let dialog = asked.dialog();
        let texts: Vec<_> = descendants(dialog.upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Label>().ok())
            .map(|label| label.text().to_string())
            .collect();
        assert!(texts.contains(&"5.jpg".to_owned()) && !texts.contains(&"6.jpg".to_owned()));
        assert!(texts.contains(&"…and 2 more".to_owned()), "{texts:?}");
        asked.screen.click(&button(&dialog, text));
        assert_eq!(asked.answered(), expected);
    }
}
