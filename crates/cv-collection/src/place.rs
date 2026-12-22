//! Де лежить колекція і що в ній означає шлях, зокрема через символьні посилання.
//!
//! Індекс і кеш мініатюр знають лише справжні шляхи: інакше кожне посилання на теку мало б
//! власні копії мініатюр.

use std::collections::HashMap;

use cv_core::fs::resolve_links;
use cv_core::path;

use crate::error::{Error, Result};
use crate::index::SERVICE_DIRECTORY;

/// Шляхи тут уже повні, тож робоча тека ні на що не впливає.
const WORKING_DIRECTORY: &str = "/";

/// Теки, посилання в яких уже розкрито: у пачці елементи здебільшого з однієї теки.
#[derive(Debug, Default)]
pub(crate) struct Links(HashMap<String, Option<String>>);

impl Links {
    /// Справжній шлях теки; `None` — посилання зациклені.
    fn resolve(&mut self, directory: &str) -> Option<&str> {
        if !self.0.contains_key(directory) {
            let real = resolve_links(directory, WORKING_DIRECTORY);
            self.0.insert(directory.to_owned(), real);
        }
        self.0.get(directory)?.as_deref()
    }

    /// Забуває все: відтепер посилання могли змінитися.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// Тека колекції.
#[derive(Debug, Clone)]
pub struct Place {
    root: String,
    /// Корінь із розкритими посиланнями: з ним порівнюються справжні шляхи файлів.
    real_root: String,
}

impl Place {
    /// Колекція в теці `root`; шлях має бути повним.
    #[must_use]
    pub fn new(root: &str) -> Self {
        let root = path::normalize(root, WORKING_DIRECTORY);
        let real_root = resolve_links(&root, WORKING_DIRECTORY).unwrap_or_else(|| root.clone());
        Self { root, real_root }
    }

    /// Корінь колекції.
    #[must_use]
    pub fn root(&self) -> &str {
        &self.root
    }

    /// Службова тека колекції: база, мініатюри й обличчя.
    #[must_use]
    pub fn service_directory(&self) -> String {
        service_directory(&self.root)
    }

    /// Шлях від кореня колекції (порожній — сам корінь). `None` — шлях поза колекцією або в
    /// її службовій теці. Посилання не розкриваються.
    #[must_use]
    pub fn relative(&self, path: &str) -> Option<String> {
        inside(&self.root, &path::normalize(path, WORKING_DIRECTORY))
    }

    /// Те саме для самого елемента: корінь колекції ним не є.
    pub(crate) fn relative_element(&self, path: &str) -> Option<String> {
        self.relative(path).filter(|relative| !relative.is_empty())
    }

    /// Повний шлях того, що в індексі лежить за шляхом `relative`.
    #[must_use]
    pub fn absolute(&self, relative: &str) -> String {
        if relative.is_empty() {
            self.root.clone()
        } else {
            path::combine(&self.root, relative)
        }
    }

    /// Шлях у колекції до файла, на який насправді веде `path` (через посилання в будь-якій
    /// його частині), або сам `path`, якщо той файл поза колекцією.
    #[must_use]
    pub fn real_path(&self, path: &str) -> String {
        self.real_relative(path)
            .map_or_else(|| path.to_owned(), |relative| self.absolute(&relative))
    }

    /// Чи є в індексі вміст теки: тека-посилання, що веде за межі колекції, — ні.
    #[must_use]
    pub fn indexes_contents_of(&self, directory: &str) -> bool {
        self.real_relative(directory).is_some()
    }

    /// Шлях в індексі того, на що насправді веде `path`.
    pub(crate) fn real_relative(&self, path: &str) -> Option<String> {
        inside(&self.real_root, &resolve_links(path, WORKING_DIRECTORY)?)
    }

    /// Шлях в індексі елемента, який змінює на диску крок; `None` — крок міняє щось поза
    /// колекцією.
    ///
    /// Теки над елементом розкриваються через посилання, а він сам — ні: файл у теці-посиланні
    /// — це справжній файл, а видалене чи перейменоване посилання — лише посилання, не тека,
    /// до якої воно веде.
    ///
    /// # Errors
    ///
    /// Поки колекція відкрита, змінювати не можна ні її корінь і теки над ним, ні службову
    /// теку.
    pub(crate) fn locate(&self, path: &str, links: &mut Links) -> Result<Option<String>> {
        let normalized = path::normalize(path, WORKING_DIRECTORY);
        let parent = path::parent(&normalized);
        let real = links
            .resolve(parent)
            .filter(|_| !parent.is_empty())
            .map_or_else(
                || normalized.clone(),
                |parent| path::combine(parent, path::file_name(&normalized)),
            );

        if holds(&real, &self.real_root) || holds(&normalized, &self.root) {
            return Err(Error::HoldsCollection(path.to_owned()));
        }
        if holds(&service_directory(&self.real_root), &real)
            || holds(&service_directory(&self.root), &normalized)
        {
            return Err(Error::HoldsData(path.to_owned()));
        }
        Ok(inside(&self.real_root, &real).or_else(|| inside(&self.root, &normalized)))
    }

    /// Чи змінює колекцію крок, який змінює на диску ці шляхи.
    ///
    /// # Errors
    ///
    /// Хоч один із них змінювати не можна ([`Place::locate`]).
    pub(crate) fn is_changed_by(&self, paths: &[&str], links: &mut Links) -> Result<bool> {
        let mut is_changed = false;
        for path in paths {
            is_changed |= self.locate(path, links)?.is_some();
        }
        Ok(is_changed)
    }

    /// Як показувати шляхи з індексу, знайдені в теці `folder`: якщо вона веде через
    /// посилання, то через нього ж, як у файловому менеджері.
    #[must_use]
    pub fn link_view(&self, folder: &str) -> LinkView {
        LinkView {
            path: path::normalize(folder, WORKING_DIRECTORY),
            real_path: self.real_path(folder),
        }
    }
}

/// Тека, що через посилання веде до теки колекції: шляхи всередині справжньої теки показуються
/// всередині неї.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkView {
    path: String,
    real_path: String,
}

impl LinkView {
    /// Шлях так, як його видно з теки; поза справжньою текою — як є.
    #[must_use]
    pub fn show(&self, path: &str) -> String {
        // Здебільшого тека — не посилання.
        if self.path == self.real_path {
            return path.to_owned();
        }
        match path::relative_to(&self.real_path, path, WORKING_DIRECTORY).as_deref() {
            None => path.to_owned(),
            Some(".") => self.path.clone(),
            Some(relative) => path::combine(&self.path, relative),
        }
    }
}

fn holds(directory: &str, path: &str) -> bool {
    path::relative_to(directory, path, WORKING_DIRECTORY).is_some()
}

fn service_directory(root: &str) -> String {
    path::combine(root, SERVICE_DIRECTORY)
}

/// Шлях від кореня, якщо він у ньому й не в службовій теці.
fn inside(root: &str, path: &str) -> Option<String> {
    let relative = path::relative_to(root, path, WORKING_DIRECTORY)?;
    if relative == "." {
        return Some(String::new());
    }
    let is_service = path::explode(&relative).next() == Some(SERVICE_DIRECTORY);
    (!is_service).then_some(relative)
}
