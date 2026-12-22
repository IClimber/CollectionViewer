//! Чи показує вікно те саме, що в колекції.

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use cv_collection::collection::Collection;
use cv_collection::error::Result;
use gtk::glib;
use gtk::prelude::*;

use crate::dialogs;
use crate::window::MainWindow;
use crate::window::work::Kind;

/// Сканування знаходить нові обличчя щомиті, а люди читаються всі: частіше їх не перечитувати.
const SCAN_PAUSE: Duration = Duration::from_secs(1);

/// Пам'ятає, який стан людей колекції показано у вікні.
#[derive(Debug, Default)]
pub(super) struct Fresh {
    version: Cell<Option<u64>>,
    /// Який читали останнім, хай навіть невдало.
    tried: Cell<Option<u64>>,
    is_loading: Cell<bool>,
}

impl Fresh {
    pub(super) fn is_loading(&self) -> bool {
        self.is_loading.get()
    }

    /// Який стан показано.
    pub(super) fn version(&self) -> Option<u64> {
        self.version.get()
    }

    /// Чи треба перечитати людей. Якщо так, читання вже вважається розпочатим: далі —
    /// [`Fresh::load`].
    pub(super) fn start_loading(&self, collection: &Collection) -> bool {
        let is_needed = !self.is_loading() && self.is_stale(collection);
        if is_needed {
            self.is_loading.set(true);
        }
        is_needed
    }

    fn is_stale(&self, collection: &Collection) -> bool {
        self.tried.get() != Some(collection.people_version())
    }

    /// Читає людей у фоні й показує, доки показане не стане таким, як у колекції. Читання не
    /// накладаються: зміну, що сталася під час одного, побачить наступне за ним. Невдале вдруге
    /// не починається, доки люди не зміняться: воно лише показало б ту саму помилку.
    pub(super) async fn load<T: Send + 'static>(
        &self,
        main: &MainWindow,
        window: &gtk::Window,
        collection: &Arc<Collection>,
        read: impl Fn(&Collection) -> Result<T> + Clone + Send + 'static,
        show: impl Fn(T),
    ) {
        let mut is_first = true;
        while window.is_visible() && self.is_stale(collection) {
            if !is_first && main.is_running(Kind::Scan) {
                glib::timeout_future(SCAN_PAUSE).await;
            }
            is_first = false;
            self.tried.set(Some(collection.people_version()));
            let read = read.clone();
            let read = dialogs::read(window, collection, move |collection| {
                // Знайдене скануванням записалося б посеред читання й саме здалося б зміною.
                collection.flush_scan_results();
                Ok((collection.people_version(), read(collection)?))
            });
            if let Some((version, read)) = read.await {
                self.tried.set(Some(version));
                self.version.set(Some(version));
                show(read);
            }
        }
        self.is_loading.set(false);
    }

    /// Показане вже не те, хоча люди не змінилися.
    pub(super) fn forget(&self) {
        self.tried.set(None);
    }
}
