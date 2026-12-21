//! Групи схожих зображень і відео за їхнім `p_hash`.
//!
//! Групи збирає один жадібний прохід за порядком файлів, тобто він за своєю природою
//! послідовний. Тому він іде блоками: схожі для кількох наступних файлів шукаються
//! паралельно, а в групи складаються по порядку. Результат той самий, що й без блоків.

mod close;
mod index;

use std::sync::Mutex;

use cv_core::cancel::{Cancel, Cancelled};
use cv_media::kind::MediaKind;
use rayon::prelude::*;

use crate::collection::Collection;
use crate::element::{Element, for_each_file};
use crate::error::Result;
use crate::lock;
use index::{HammingIndex, Match, Request, Stop};

/// Скільки пар блок може тримати в пам'яті: коли їх більше, він ділиться навпіл.
const MAX_MATCHES: usize = 1 << 23;

/// Як складати групи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    /// Кожен файл щонайбільше в одній групі.
    Exclusive,
    /// Кожна пара схожих файлів разом хоч в одній групі.
    AllPairs,
}

/// Що вважати дублікатами.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// На скільки бітів щонайбільше може відрізнятися `p_hash`.
    pub max_distance: u32,
    /// Як складати групи.
    pub grouping: Grouping,
    /// Скільки файлів щонайбільше в усіх групах разом.
    pub max_rows: usize,
}

/// Знайдені групи: номери в ряду хешів.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups {
    /// Першим у групі йде файл, на який схожі решта, далі — найсхожіші на нього.
    pub groups: Vec<Vec<u32>>,
    /// Пошук зупинився на [`Options::max_rows`].
    pub is_truncated: bool,
}

/// Шукає групи серед `hashes`; їхній порядок задає порядок груп. `progress` дізнається частку
/// зробленого, коли зростає відсоток.
///
/// # Errors
///
/// [`Cancelled`], якщо попросили зупинитися.
pub fn find(
    hashes: &[u64],
    options: Options,
    cancel: &Cancel,
    progress: &(dyn Fn(f64) + Sync),
) -> std::result::Result<Groups, Cancelled> {
    let index = HammingIndex::new(hashes, options.max_distance);
    find_in(&index, hashes.len(), options, MAX_MATCHES, cancel, progress)
}

/// `count` — скільки хешів у `index`.
fn find_in(
    index: &HammingIndex<'_>,
    count: usize,
    options: Options,
    max_matches: usize,
    cancel: &Cancel,
    progress: &(dyn Fn(f64) + Sync),
) -> std::result::Result<Groups, Cancelled> {
    let progress = Progress::new(count, progress);
    let mut builder = Builder::new(count, options);
    let mut start = 0;
    // Блоки ростуть, поки пар мало: у більшому більше хешів читають той самий кошик разом.
    let mut size = 1;
    while start < count && !builder.found.is_truncated {
        cancel.check()?;
        let end = (start + size).min(count);
        let leaders: Vec<u32> = (index_of(start)..index_of(end))
            .filter(|&leader| builder.can_lead(leader))
            .collect();
        let request = Request {
            leaders: &leaders,
            // Для одного хеша треба знайти все, скільки б його не було.
            max_matches: if leaders.len() > 1 {
                max_matches
            } else {
                usize::MAX
            },
            cancel,
            progress: &|done| progress.report(start, end, done),
        };
        let matches = match index.search(&request, |leader, other| builder.can_join(leader, other))
        {
            Ok(matches) => matches,
            Err(Stop::Cancelled) => return Err(Cancelled),
            Err(Stop::TooMany) => {
                size = ((end - start) / 2).max(1);
                continue;
            }
        };

        for similar in matches.chunk_by(|a, b| a.leader == b.leader) {
            builder.add(similar);
        }
        if matches.len() < max_matches / 4 {
            size = (2 * (end - start)).min(count);
        }
        progress.report(start, end, 1.0);
        start = end;
    }
    Ok(builder.found)
}

/// Знайдені дублікати.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicates {
    /// Першим у групі йде файл, на який схожі решта, далі — найсхожіші на нього.
    pub groups: Vec<Vec<Element>>,
    /// Скільки зображень і відео пропущено, бо в них ще немає `p_hash`.
    pub without_p_hash: usize,
    /// Груп було більше, ніж дозволено показати.
    pub is_truncated: bool,
}

impl Collection {
    /// Шукає дублікати серед файлів із `p_hash` у теці й усіх її підтеках; порядок файлів — за
    /// часом появи в колекції. Диск не перевіряється. `progress` дізнається частку зробленого.
    ///
    /// # Errors
    ///
    /// Тека поза колекцією, колекцію закрито, попросили зупинитися або помилка `SQLite`.
    pub fn duplicates(
        &self,
        directory: &str,
        options: Options,
        cancel: &Cancel,
        progress: &(dyn Fn(f64) + Sync),
    ) -> Result<Duplicates> {
        let folder = self.folder(directory)?;
        let mut files: Vec<(i64, u64)> = Vec::new();
        let mut without_p_hash = 0;
        self.read_current(|connection| {
            for_each_file(connection, &folder, "id, p_hash, full_path", |row| {
                if let Some(p_hash) = row.get::<_, Option<i64>>(1)? {
                    files.push((row.get(0)?, p_hash.cast_unsigned()));
                } else if MediaKind::of(row.get_ref(2)?.as_str()?).is_some() {
                    without_p_hash += 1;
                }
                Ok(())
            })
        })?;
        files.par_sort_unstable();
        let (ids, hashes): (Vec<i64>, Vec<u64>) = files.into_iter().unzip();
        let found = find(&hashes, options, cancel, progress)?;

        let mut groups = Vec::with_capacity(found.groups.len());
        self.read_current(|connection| {
            for group in &found.groups {
                // Поки йшов пошук, файл міг зникнути з індексу.
                let members = group
                    .iter()
                    .filter_map(|&file| Element::get(connection, ids[file as usize]).transpose())
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                if members.len() > 1 {
                    groups.push(members);
                }
            }
            Ok(())
        })?;
        Ok(Duplicates {
            groups,
            without_p_hash,
            is_truncated: found.is_truncated,
        })
    }
}

/// Номери файлів — 32-бітні: стільки їх у колекції не буває.
#[allow(clippy::cast_possible_truncation)]
fn index_of(position: usize) -> u32 {
    position as u32
}

/// Групи, складені досі. Поки блок шукається паралельно, вони не міняються.
struct Builder {
    options: Options,
    found: Groups,
    /// Групи кожного файла за зростанням.
    groups_of: Vec<Vec<u32>>,
    rows: usize,
}

impl Builder {
    fn new(count: usize, options: Options) -> Self {
        Self {
            options,
            found: Groups {
                groups: Vec::new(),
                is_truncated: false,
            },
            groups_of: vec![Vec::new(); count],
            rows: 0,
        }
    }

    fn groups_of(&self, file: u32) -> &[u32] {
        &self.groups_of[file as usize]
    }

    /// Чи може файл почати групу.
    fn can_lead(&self, file: u32) -> bool {
        match self.options.grouping {
            Grouping::Exclusive => self.groups_of(file).is_empty(),
            Grouping::AllPairs => true,
        }
    }

    /// Чи може файл `other` піти до групи файла `leader`.
    fn can_join(&self, leader: u32, other: u32) -> bool {
        match self.options.grouping {
            Grouping::Exclusive => self.groups_of(other).is_empty(),
            Grouping::AllPairs => !have_common(self.groups_of(leader), self.groups_of(other)),
        }
    }

    /// Складає групу файла зі схожих на нього, найсхожіші першими.
    fn add(&mut self, similar: &[Match]) {
        let leader = similar[0].leader;
        if self.found.is_truncated || !self.can_lead(leader) {
            return;
        }
        // Попередні групи блоку могли забрати частину файлів.
        let members = similar
            .iter()
            .map(|found| found.index)
            .filter(|&other| self.can_join(leader, other));
        let mut group: Vec<u32> = std::iter::once(leader).chain(members).collect();
        if group.len() < 2 {
            return;
        }
        let left = self.options.max_rows - self.rows;
        if group.len() > left {
            self.found.is_truncated = true;
            group.truncate(left);
            if group.len() < 2 {
                return;
            }
        }

        let number = index_of(self.found.groups.len());
        for &file in &group {
            self.groups_of[file as usize].push(number);
        }
        self.rows += group.len();
        self.found.groups.push(group);
    }
}

/// Чи є в обох рядах однакове число; обидва ряди зростають.
fn have_common(mut first: &[u32], mut second: &[u32]) -> bool {
    while let ([a, first_rest @ ..], [b, second_rest @ ..]) = (first, second) {
        match a.cmp(b) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => first = first_rest,
            std::cmp::Ordering::Greater => second = second_rest,
        }
    }
    false
}

/// Поступ усього пошуку, складений із поступу блоків. Звіти йдуть із різних потоків, і
/// запізнілі пропускаються.
struct Progress<'a> {
    count: usize,
    report: &'a (dyn Fn(f64) + Sync),
    reported: Mutex<Option<u32>>,
}

impl<'a> Progress<'a> {
    fn new(count: usize, report: &'a (dyn Fn(f64) + Sync)) -> Self {
        Self {
            count,
            report,
            reported: Mutex::default(),
        }
    }

    /// Зроблено частку `done` блоку від `start` до `end`.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn report(&self, start: usize, end: usize, done: f64) {
        let done = (start as f64 + (end - start) as f64 * done) / self.count as f64;
        let percent = Some((done * 100.0) as u32);
        let mut reported = lock(&self.reported);
        if percent > *reported {
            *reported = percent;
            (self.report)(done);
        }
    }
}

#[cfg(test)]
mod tests;
