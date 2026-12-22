//! Поступ довгої операції.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use cv_core::cancel::Cancel;
use cv_core::progress::Progress;
use gtk::prelude::*;
use gtk::{glib, pango};

use super::frame::Dialog;
use crate::widgets::line;

/// Коротка операція встигає закінчитися раніше, і діалог не блимає.
pub const SHOW_DELAY: Duration = Duration::from_millis(750);

/// Як часто діалог дивиться, що зроблено.
const REFRESH: Duration = Duration::from_millis(50);

/// Що можна робити у вікні, доки триває операція.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meanwhile {
    /// Працювати далі.
    Work,
    /// Лише чекати на неї.
    Wait,
}

/// Чекає на операцію, а якщо вона триває довго, показує її поступ із кнопкою Cancel.
///
/// Закрите вікно, це чи головне, теж скасовує операцію. Результат повертає сама операція:
/// скасована вирішує сама, що лишилося зробленим.
pub async fn with_progress<T>(
    parent: &gtk::Window,
    title: &str,
    meanwhile: Meanwhile,
    progress: &Arc<Progress>,
    cancel: &Arc<Cancel>,
    operation: impl Future<Output = T>,
) -> T {
    let owner_closed = parent.connect_unmap(glib::clone!(
        #[strong]
        cancel,
        move |_| cancel.cancel()
    ));
    let result = watch(parent, title, meanwhile, progress, cancel, operation).await;
    parent.disconnect(owner_closed);
    result
}

async fn watch<T>(
    parent: &gtk::Window,
    title: &str,
    meanwhile: Meanwhile,
    progress: &Arc<Progress>,
    cancel: &Arc<Cancel>,
    operation: impl Future<Output = T>,
) -> T {
    let mut operation = std::pin::pin!(operation);
    if let Ok(result) = glib::future_with_timeout(SHOW_DELAY, operation.as_mut()).await {
        return result;
    }
    if !parent.is_mapped() {
        return operation.await;
    }
    let window = window(parent, title, Arc::clone(progress), Arc::clone(cancel));
    window.set_modal(meanwhile == Meanwhile::Wait);
    window.present();
    let result = operation.await;
    window.destroy();
    result
}

fn window(
    parent: &gtk::Window,
    title: &str,
    progress: Arc<Progress>,
    cancel: Arc<Cancel>,
) -> gtk::Window {
    let dialog = Dialog::new(parent, title);
    let window = dialog.window().clone();

    // Шлях обрізається з початку: назву файла видно завжди.
    let item = line("", pango::EllipsizeMode::Start, &["text-small", "muted"]);
    let bar = gtk::ProgressBar::new();
    dialog.body().append(&item);
    dialog.body().append(&bar);

    dialog.add_cancel("Cancel");
    window.connect_close_request(move |_| {
        cancel.cancel();
        glib::Propagation::Proceed
    });

    refresh(&item, &bar, &progress);
    glib::timeout_add_local(
        REFRESH,
        glib::clone!(
            #[weak]
            item,
            #[weak]
            bar,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                refresh(&item, &bar, &progress);
                glib::ControlFlow::Continue
            }
        ),
    );
    window
}

fn refresh(item: &gtk::Label, bar: &gtk::ProgressBar, progress: &Progress) {
    let latest = progress.latest();
    item.set_label(&latest.item);
    match latest.fraction {
        Some(fraction) => bar.set_fraction(fraction),
        None => bar.pulse(),
    }
}
