//! Кадр відео: його дістають `ffprobe` і `ffmpeg`, встановлені в системі.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde::Deserialize;
use tempfile::TempDir;

use crate::error::{Error, Result};

/// Відео, довше за стільки секунд, дає кадр із [`LATE`], решта — з [`EARLY`].
const LONG: f64 = 10.0;
const LATE: f64 = 8.0;
const EARLY: f64 = 1.0;
/// Потік не буває коротший: така тривалість означає, що її не записано.
const UNKNOWN: f64 = 0.01;

/// Так `ffmpeg` каже, що кадру не записав, — байдуже чому.
const NOTHING_WRITTEN: &str = "Nothing was written into output file";
/// Так `ffmpeg` каже про збій, який може минути: файл не прочитався, забракло пам'яті чи потоків,
/// його самого зупинили. У зіпсованого чи обрізаного відео цих слів немає.
const FAILURES: [&str; 4] = [
    "Error during demuxing",
    "Cannot allocate memory",
    "Resource temporarily unavailable",
    "Exiting normally, received signal",
];

/// Кадр відео в тимчасовому файлі; файл зникає разом із цим значенням.
#[derive(Debug)]
pub(crate) struct Frame(TempDir);

/// Звідки брати кадр.
#[derive(Debug, PartialEq)]
struct Place {
    second: f64,
    /// Номер серед усіх потоків файла.
    stream: u32,
}

/// Відповідь `ffprobe`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Probe {
    streams: Vec<Stream>,
    format: Format,
}

#[derive(Debug, Deserialize)]
struct Stream {
    index: u32,
    #[serde(default)]
    codec_type: String,
    #[serde(default)]
    duration: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Format {
    duration: Option<String>,
}

impl Frame {
    pub(crate) fn take(video: &Path) -> Result<Self> {
        let place =
            place(&probe(video)?).ok_or_else(|| Error::Video("there is no video in it".into()))?;
        let mut frame = Self::at(video, &place)?;
        // Відео вже скінчилося: воно коротше за секунду чи за свій звук. Після збою перший кадр не
        // береться: він лишився б у колекції замість потрібного.
        if frame.is_none() && place.second > 0.0 {
            let start = Place {
                second: 0.0,
                ..place
            };
            frame = Self::at(video, &start)?;
        }
        frame.ok_or_else(|| Error::Video("there is no frame in it".into()))
    }

    /// `None` — у цьому місці кадру немає.
    fn at(video: &Path, place: &Place) -> Result<Option<Self>> {
        let frame = Self(tempfile::tempdir()?);
        let output = run("ffmpeg", &frame_arguments(video, place, &frame.path()))?;
        let is_success = output.status.success();
        if is_success && frame.path().exists() {
            return Ok(Some(frame));
        }
        let messages = String::from_utf8_lossy(&output.stderr);
        if is_frame_absent(is_success, &messages) {
            return Ok(None);
        }
        Err(Error::Video(
            messages.lines().last().unwrap_or_default().to_owned(),
        ))
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.0.path().join("frame.jpg")
    }
}

/// Чи кадру не вийшло тому, що його там немає, а не через збій. Буває, що `ffmpeg` і без кадру
/// завершується успішно.
fn is_frame_absent(is_success: bool, messages: &str) -> bool {
    (is_success || messages.contains(NOTHING_WRITTEN))
        && !FAILURES.iter().any(|failure| messages.contains(failure))
}

fn probe(video: &Path) -> Result<Probe> {
    let output = run(
        "ffprobe",
        &[
            "-v".as_ref(),
            "panic".as_ref(),
            "-print_format".as_ref(),
            "json=c=1".as_ref(),
            "-show_entries".as_ref(),
            "format=duration:stream=index,codec_type,duration".as_ref(),
            video.as_os_str(),
        ],
    )?;
    serde_json::from_slice(&output.stdout).map_err(|error| Error::Video(error.to_string()))
}

/// `None` — у файлі немає відео, лише звук чи щось інше.
fn place(probe: &Probe) -> Option<Place> {
    let video = probe.streams.iter().find(|stream| stream.is("video"))?;
    let whole = seconds(probe.format.duration.as_ref());

    // Звук буває довший за саме відео.
    let longest = probe
        .streams
        .iter()
        .filter(|stream| stream.is("video") || stream.is("audio"))
        .map(|stream| stream.length(whole))
        .fold(0.0, f64::max);
    let second = if longest > LONG {
        LATE
    } else {
        EARLY.min(longest)
    };
    Some(Place {
        second,
        stream: video.index,
    })
}

impl Stream {
    fn is(&self, kind: &str) -> bool {
        self.codec_type == kind
    }

    /// Скільки секунд триває; `whole` — тривалість усього файла.
    fn length(&self, whole: f64) -> f64 {
        match seconds(self.duration.as_ref()) {
            own if own > UNKNOWN || !self.is("video") => own,
            _ => whole,
        }
    }
}

fn seconds(duration: Option<&String>) -> f64 {
    duration
        .and_then(|duration| duration.parse().ok())
        .unwrap_or(0.0)
}

/// Міняти їх не можна: від кадру залежить `p_hash`, який лежить у колекціях.
fn frame_arguments(video: &Path, place: &Place, frame: &Path) -> Vec<OsString> {
    let time = Duration::from_secs_f64(place.second);
    let seek = format!("0:00:{:02}.{:03}", time.as_secs(), time.subsec_millis());
    vec![
        "-ss".into(),
        seek.into(),
        "-i".into(),
        video.into(),
        "-frames:v".into(),
        "1".into(),
        "-map".into(),
        format!("0:{}", place.stream).into(),
        "-n".into(),
        frame.into(),
    ]
}

fn run(program: &str, arguments: &[impl AsRef<OsStr>]) -> Result<Output> {
    Command::new(program)
        .args(arguments)
        // Інакше ffmpeg читав би команди з термінала, з якого запущено програму.
        .stdin(Stdio::null())
        .output()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Error::Video(format!("{program} is not installed")),
            _ => Error::Io(error),
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn stream(index: u32, codec_type: &str, duration: Option<&str>) -> Stream {
        Stream {
            index,
            codec_type: codec_type.to_owned(),
            duration: duration.map(str::to_owned),
        }
    }

    fn place_in(streams: Vec<Stream>, whole: &str) -> Option<(f64, u32)> {
        let format = Format {
            duration: Some(whole.to_owned()),
        };
        place(&Probe { streams, format }).map(|place| (place.second, place.stream))
    }

    #[test]
    fn commands_are_as_expected() {
        let reference = cv_fixtures::expected_json("video-commands.json");
        for video in reference.as_array().unwrap() {
            if !video["frame_created"].as_bool().unwrap() {
                continue;
            }
            let name = video["file"].as_str().unwrap();
            let path = cv_fixtures::root().join("corpora/videos").join(name);
            let place = place(&probe(&path).unwrap()).unwrap();
            let arguments = frame_arguments("{video}".as_ref(), &place, "{frame}".as_ref());

            let expected = video["commands"].as_array().unwrap().last().unwrap();
            assert_eq!(arguments, cv_fixtures::strings(expected)[1..], "{name}");
        }
    }

    #[test]
    fn a_missing_frame_is_told_from_a_failure() {
        let videos = cv_fixtures::root().join("corpora/videos");
        let place = Place {
            second: 1.0,
            stream: 0,
        };
        assert!(
            Frame::at(&videos.join("short.mp4"), &place)
                .unwrap()
                .is_none()
        );
        let broken = Frame::at(&videos.join("broken.mp4"), &place);
        assert!(matches!(broken, Err(Error::Video(_))), "{broken:?}");
    }

    #[test]
    fn messages_of_ffmpeg_tell_a_failure() {
        const ABSENT: &str = "[out#0/image2 @ 0x1] Nothing was written into output file, because \
             at least one of its streams received no packets.\nConversion failed!";
        assert!(is_frame_absent(false, ABSENT));
        assert!(is_frame_absent(true, ""));

        assert!(!is_frame_absent(false, ""));
        // Кадру `ffmpeg` не записав і тут, але через збій.
        for failure in [
            "[in#0/matroska,webm @ 0x1] Error during demuxing: Input/output error",
            "[vist#0:0/h264 @ 0x1] Error submitting packet to decoder: Cannot allocate memory",
            "[out#0/image2 @ 0x1] pthread_create() failed: Resource temporarily unavailable",
            "Exiting normally, received signal 15.",
        ] {
            assert!(
                !is_frame_absent(false, &format!("{failure}\n{ABSENT}")),
                "{failure}"
            );
        }
    }

    #[test]
    fn the_first_video_stream_gives_the_frame() {
        let streams = vec![
            stream(0, "audio", Some("20.0")),
            stream(1, "video", Some("20.0")),
            stream(2, "video", Some("20.0")),
        ];
        assert_eq!(place_in(streams, "20.0"), Some((8.0, 1)));
        assert_eq!(place_in(vec![stream(0, "audio", None)], "20.0"), None);
    }

    #[test]
    fn the_length_of_the_file_stands_in_for_an_unknown_length_of_the_video() {
        assert_eq!(
            place_in(vec![stream(0, "video", None)], "12.0"),
            Some((8.0, 0))
        );
    }
}
