//! Архіви: створення ZIP і розпакування того, що читає libarchive.
//!
//! Обидві дії — один крок колекції, який або вдається цілком, або нічого по собі не лишає.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use compress_tools::{
    ArchiveContents, ArchiveIteratorBuilder, Ownership, uncompress_archive_with_encoding,
    uncompress_data,
};
use cv_core::cancel::{Cancel, Cancelled};
use cv_core::fs::{EmptyLookup, LocalEntryLookup};
use cv_core::name::generate::{PlacedNames, available_name};
use cv_core::path;
use jiff::ZonedDateTime;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::copy::{OpenFolders, read_chunks};
use crate::disk;
use crate::error::{Error, Result};
use crate::operation::{Context, create};
use crate::progress::Meter;

const ZIP_EXTENSION: &str = ".zip";
const EXTENSIONS: [&str; 7] = ["zip", "rar", "7z", "gzip", "tar.gz", "tar", "gz"];
/// Розширення, за якими може бути й архів, і один стиснутий файл.
const GZIP_EXTENSIONS: [&str; 2] = ["gz", "gzip"];
/// З цього починається кожен файл gzip.
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// Чи це архів, який можна розпакувати; вирішує розширення.
#[must_use]
pub fn is_archive(path: &str) -> bool {
    name_without_extension(path).is_some()
}

/// Назва архіву без його розширення.
fn name_without_extension(path: &str) -> Option<&str> {
    let name = path::file_name(path);
    let extension = path::extensions(name).find(|extension| is_one_of(extension, &EXTENSIONS))?;
    Some(&name[..name.len() - extension.len() - 1])
}

fn is_one_of(extension: &str, known: &[&str]) -> bool {
    known.iter().any(|it| it.eq_ignore_ascii_case(extension))
}

/// Складає елементи в новий архів `name`.zip у теці `directory` і повертає його шлях.
/// Порожніх тек в архіві немає, а посилання стає тим, куди веде.
///
/// # Errors
///
/// Так назвати не можна, попросили зупинитися, щось не прочиталося чи не записалося; архіву
/// тоді немає.
pub fn pack(
    sources: &[String],
    directory: &str,
    name: &str,
    context: &Context<'_>,
) -> Result<String> {
    let name = format!("{name}{ZIP_EXTENSION}");
    let name = available_name(&LocalEntryLookup, Path::new(directory), &name, false);
    let archive = disk::new_path(directory, &name)?;
    // Архів може з'явитися в самій теці, яку архівують: до переліку він потрапити не має.
    let files = list_sources(sources, context)?;
    create(&archive, false, context, || {
        let file = File::create_new(&archive)
            .map_err(|error| disk::taken_or_io(archive.as_ref(), error))?;
        write_zip(file, &archive, &files, context)
    })?;
    Ok(archive)
}

/// Розпаковує архів у нову теку поруч: `directory`/назва архіву без розширення. Повертає її
/// шлях.
///
/// # Errors
///
/// Це не архів, він пошкоджений, зашифрований чи пише за межі своєї теки, попросили
/// зупинитися або помилка диска; теки тоді немає.
pub fn unpack(archive: &str, directory: &str, context: &Context<'_>) -> Result<String> {
    let name = name_without_extension(archive)
        .ok_or_else(|| Error::Archive(archive.into(), "It is not an archive.".to_owned()))?;
    let name = available_name(&LocalEntryLookup, Path::new(directory), name, true);
    let target = disk::new_path(directory, &name)?;
    create(&target, true, context, || {
        disk::create_directory(Path::new(&target))?;
        extract(archive, Path::new(&target), context)
    })?;
    Ok(target)
}

/// Файл, який піде в архів.
struct Packed {
    path: String,
    /// Назва в архіві: шлях від теки, де лежить вибраний елемент.
    name: String,
    size: u64,
}

fn list_sources(sources: &[String], context: &Context<'_>) -> Result<Vec<Packed>> {
    (context.report)(None, "Preparing…");
    let mut files = Vec::new();
    let mut placed = PlacedNames::default();
    for source in sources {
        // У результатах пошуку бувають однойменні елементи з різних тек.
        let mut name = path::file_name(source).to_owned();
        if placed.contains(&name) {
            let is_directory = Path::new(source).is_dir();
            name = placed.number(&EmptyLookup, Path::new(""), &name, is_directory);
        }
        let mut open = OpenFolders::default();
        list_files(source, &name, context.cancel, &mut open, &mut files)?;
        placed.insert(name);
    }
    Ok(files)
}

fn write_zip(file: File, archive: &str, files: &[Packed], context: &Context<'_>) -> Result<()> {
    let mut meter = Meter::new(
        context.report,
        context.size_unit_limit,
        "Archiving",
        files.len(),
        files.iter().map(|file| file.size).sum(),
    );
    let mut writer = ZipWriter::new(BufWriter::new(file));
    let mut buffer = Vec::new();
    for file in files {
        context.cancel.check()?;
        meter.step_started(&file.path, file.size);
        start_file(&mut writer, archive, file)?;
        let (path, cancel) = (Path::new(&file.path), context.cancel);
        let source = File::open(path).map_err(Error::io(path))?;
        read_chunks(&source, path, &mut buffer, &mut meter, cancel, |chunk| {
            writer.write_all(chunk).map_err(Error::archive(archive))
        })?;
        meter.step_finished();
    }
    let mut output = writer.finish().map_err(Error::archive(archive))?;
    output.flush().map_err(Error::archive(archive))
}

/// Усі файли елемента, з прихованими; посилання розкриваються.
fn list_files(
    path: &str,
    name: &str,
    cancel: &Cancel,
    open: &mut OpenFolders,
    files: &mut Vec<Packed>,
) -> Result<()> {
    cancel.check()?;
    // Чого не прочитати, про те скаже його архівування.
    let data = Path::new(path).metadata().ok();
    let Some(folder) = data.as_ref().filter(|data| data.is_dir()) else {
        files.push(Packed {
            path: path.to_owned(),
            name: name.to_owned(),
            size: data.map_or(0, |data| data.len()),
        });
        return Ok(());
    };
    open.enter(path.as_ref(), folder)?;
    for entry in fs::read_dir(path).map_err(Error::io(path.as_ref()))? {
        let entry = entry.map_err(Error::io(path.as_ref()))?;
        let inner = entry.file_name();
        let inner = inner.to_string_lossy();
        list_files(
            &path::combine(path, &inner),
            &format!("{name}/{inner}"),
            cancel,
            open,
            files,
        )?;
    }
    open.leave();
    Ok(())
}

/// Починає в архіві новий файл.
fn start_file(writer: &mut ZipWriter<BufWriter<File>>, archive: &str, file: &Packed) -> Result<()> {
    let path = Path::new(&file.path);
    let data = path.metadata().map_err(Error::io(path))?;
    if !data.is_file() {
        return Err(Error::NotAFile(path.to_owned()));
    }
    // Час у ZIP місцевий і лише з 1980 року; без нього запис теж справний.
    let modified = data
        .modified()
        .ok()
        .and_then(|time| ZonedDateTime::try_from(time).ok())
        .and_then(|time| time.datetime().try_into().ok())
        .unwrap_or_default();
    let options = SimpleFileOptions::default()
        .last_modified_time(modified)
        // Запас: файл може вирости, поки архівується.
        .large_file(data.len() > u64::from(u32::MAX / 2));
    writer
        .start_file(&file.name, options)
        .map_err(Error::archive(archive))
}

fn extract(archive: &str, target: &Path, context: &Context<'_>) -> Result<()> {
    let mut source = Source::open(archive, context)?;
    let result: std::result::Result<(), Box<dyn std::error::Error>> =
        if is_single_file(archive, &mut source) {
            extract_single_file(archive, source, target).map_err(Into::into)
        } else {
            // Сама бібліотека відмовляється писати за межі теки: через `..`, через посилання чи
            // за жорстким посиланням.
            match uncompress_archive_with_encoding(source, target, Ownership::Ignore, decode_name) {
                // Deflate64, яким Windows стискає великі файли. Відмова приходить до першого запису.
                Err(compress_tools::Error::UnsupportedZipCompression(_)) => {
                    ZipArchive::new(Source::open(archive, context)?)
                        .and_then(|mut zip| zip.extract(target))
                        .map_err(Into::into)
                }
                other => other.map_err(Into::into),
            }
        };
    // І після помилки: інакше теку, закриту для запису, не прибрати.
    let tamed = disk::tame(target);
    // Читання, яке спинила кнопка Cancel, для бібліотеки — звичайна помилка.
    context.cancel.check()?;
    result.map_err(Error::archive(archive))?;
    tamed.map_err(Error::io(target))
}

/// Чи це один стиснутий файл, а не архів: у `.gz` буває й те, й те.
fn is_single_file(archive: &str, source: &mut Source<'_>) -> bool {
    if !path::extensions(archive).any(|extension| is_one_of(extension, &GZIP_EXTENSIONS)) {
        return false;
    }
    let entries = ArchiveIteratorBuilder::new(source)
        .mtree_format(false)
        .decoder(decode_name)
        .build();
    !entries
        .is_ok_and(|mut entries| matches!(entries.next(), Some(ArchiveContents::StartOfEntry(..))))
}

/// Файл зветься, як архів без розширення, — так само його називає `gunzip`.
fn extract_single_file(
    archive: &str,
    mut source: Source<'_>,
    target: &Path,
) -> compress_tools::Result<()> {
    source.seek(SeekFrom::Start(0))?;
    let mut start = [0; GZIP_MAGIC.len()];
    // Нестиснутий файл бібліотека віддала б як є.
    if source.read_exact(&mut start).is_err() || start != GZIP_MAGIC {
        return Err(io::Error::other("Unrecognized archive format").into());
    }
    source.seek(SeekFrom::Start(0))?;
    let name = name_without_extension(archive).unwrap_or_default();
    let file = File::create_new(target.join(name))?;
    uncompress_data(source, file).map(drop)
}

/// Назва з архіву. Старі ZIP не кажуть, у якому вони кодуванні: байти, що не є UTF-8,
/// показуються як Latin-1, щоб різні назви лишалися різними.
#[allow(clippy::unnecessary_wraps)] // Такого вигляду чекає бібліотека.
fn decode_name(name: &[u8]) -> compress_tools::Result<String> {
    Ok(std::str::from_utf8(name).map_or_else(
        |_| name.iter().map(|&byte| char::from(byte)).collect(),
        str::to_owned,
    ))
}

/// Файл архіву, який, поки його читають, показує поступ і спиняється на прохання.
struct Source<'a> {
    file: File,
    size: u64,
    read: u64,
    message: String,
    context: &'a Context<'a>,
}

impl<'a> Source<'a> {
    fn open(path: &str, context: &'a Context<'a>) -> Result<Self> {
        let file = File::open(path).map_err(Error::io(path.as_ref()))?;
        let size = file.metadata().map_err(Error::io(path.as_ref()))?.len();
        Ok(Self {
            file,
            size: size.max(1),
            read: 0,
            message: format!("Extracting: \"{}\"", path::file_name(path)),
            context,
        })
    }
}

impl Read for Source<'_> {
    #[allow(clippy::cast_precision_loss)] // Лише смужка в діалозі.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // `Interrupted` означало б «спробуй ще раз».
        self.context
            .cancel
            .check()
            .map_err(|cancelled: Cancelled| io::Error::other(cancelled))?;
        let read = self.file.read(buffer)?;
        self.read += read as u64;
        let fraction = (self.read as f64 / self.size as f64).min(1.0);
        (self.context.report)(Some(fraction), &self.message);
        Ok(read)
    }
}

impl Seek for Source<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}
