//! Проба: libvips і GTK4 в одному процесі.
//!
//! Готова збірка libvips 8.18.2 несе власний GLib усередині (1781 символ `g_*`
//! визначено в самій бібліотеці, назовні вона GLib не потребує). GTK4 лінкується з
//! системним GLib. Питання проби: чи можна тримати обидва в одному процесі.
//!
//! Що робить:
//!
//! 1. Ініціалізує GTK — системний GLib потрапляє в процес першим.
//! 2. Довантажує libvips і каже, звідки взявся кожен `g_*`, який викликають обидві
//!    сторони.
//! 3. Жене семпли 32×32 в кілька ниток, поки крутиться цикл GTK і оновлюється вікно.
//!    Образи libvips звільняє її власний `g_object_unref`: реєстри GObject різні.
//!
//! Запуск: `cargo run --release -- <тека з фото> [секунд] [ниток]`, на окремому екрані
//! (див. `.cargo/config.toml`).

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{Align, Application, ApplicationWindow, Label, glib};

/// Бібліотека, з якою йде програма: її кладе `cargo xtask libs`.
const VIPS_LIBRARY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../lib/libvips.so.42"
);

/// Розмір семпла для p_hash.
const SAMPLE_SIZE: c_int = 32;
/// `VIPS_SIZE_FORCE`: пропорції не зберігаються.
const VIPS_SIZE_FORCE: c_int = 3;

fn main() -> glib::ExitCode {
    assert!(
        std::env::var_os("CV_HEADLESS").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none(),
        "вікно проби відкривається лише через prototypes/headless.sh"
    );
    let mut arguments = std::env::args().skip(1);
    let directory = PathBuf::from(
        arguments
            .next()
            .unwrap_or_else(|| String::from("/home/yurii/Downloads/test")),
    );
    let seconds: u64 = arguments.next().and_then(|a| a.parse().ok()).unwrap_or(10);
    let threads: usize = arguments.next().and_then(|a| a.parse().ok()).unwrap_or(4);

    let files = images_in(&directory);
    println!("знайдено зображень: {}", files.len());
    if files.is_empty() {
        eprintln!("немає з чим працювати: {}", directory.display());
        return glib::ExitCode::FAILURE;
    }

    // 1. GTK перший: системний GLib опиняється в процесі раніше за libvips.
    let application = Application::builder()
        .application_id("io.github.iclimber.CollectionViewer.Prototype")
        .build();

    let state = Arc::new(State {
        files,
        done: AtomicU64::new(0),
        failed: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        stop: AtomicBool::new(false),
    });

    application.connect_activate(move |application| {
        let label = Label::builder()
            .label("запуск…")
            .halign(Align::Center)
            .valign(Align::Center)
            .build();
        let window = ApplicationWindow::builder()
            .application(application)
            .title("libvips + GTK4")
            .default_width(480)
            .default_height(160)
            .child(&label)
            .build();
        window.present();

        // 2. libvips — після GTK.
        let vips = match Vips::load(Path::new(VIPS_LIBRARY)) {
            Ok(vips) => Arc::new(vips),
            Err(error) => {
                eprintln!("libvips не завантажилась: {error}");
                application.quit();
                return;
            }
        };
        report_symbols(&vips);
        vips.report_registry(&state.files[0]);
        println!("пам'ять на початку: {} МіБ", resident_megabytes());

        // 3. Навантаження в кілька ниток, поки крутиться цикл GTK.
        let started = Instant::now();
        let workers: Vec<_> = (0..threads)
            .map(|number| {
                let state = Arc::clone(&state);
                let vips = Arc::clone(&vips);
                std::thread::spawn(move || state.work(&vips, number))
            })
            .collect();

        let state_for_tick = Arc::clone(&state);
        let window_for_tick = window.clone();
        glib::timeout_add_local(Duration::from_millis(100), move || {
            let done = state_for_tick.done.load(Ordering::Relaxed);
            let failed = state_for_tick.failed.load(Ordering::Relaxed);
            label.set_label(&format!(
                "семплів: {done}\nне вийшло: {failed}\nсекунд: {:.1}",
                started.elapsed().as_secs_f64()
            ));

            if started.elapsed().as_secs() % 5 == 0 && started.elapsed().subsec_millis() < 150 {
                println!(
                    "{:>3} с: семплів {done}, пам'ять {} МіБ",
                    started.elapsed().as_secs(),
                    resident_megabytes()
                );
            }

            if started.elapsed() >= Duration::from_secs(seconds) {
                state_for_tick.stop.store(true, Ordering::Relaxed);
                window_for_tick.close();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });

        // Ниток небагато, а вікно закривається разом із ними: чекаємо тут, у обробнику
        // закриття, щоб проба не лишала ниток після себе.
        let workers = std::cell::RefCell::new(Some(workers));
        let state_for_close = Arc::clone(&state);
        window.connect_close_request(move |_| {
            state_for_close.stop.store(true, Ordering::Relaxed);
            if let Some(workers) = workers.borrow_mut().take() {
                for worker in workers {
                    let _ = worker.join();
                }
            }
            let done = state_for_close.done.load(Ordering::Relaxed);
            let failed = state_for_close.failed.load(Ordering::Relaxed);
            let bytes = state_for_close.bytes.load(Ordering::Relaxed);
            println!("семплів: {done}, не вийшло: {failed}, байтів семплів: {bytes}");
            println!("пам'ять у кінці: {} МіБ", resident_megabytes());
            // SAFETY: повертає системі вільні шматки купи; нічого не змінює в програмі.
            unsafe { malloc_trim(0) };
            println!("після malloc_trim: {} МіБ", resident_megabytes());
            println!(
                "середнє за секунду: {:.0}",
                done as f64 / started.elapsed().as_secs_f64()
            );
            glib::Propagation::Proceed
        });
    });

    application.run_with_args::<&str>(&[])
}

/// Спільний стан ниток.
struct State {
    files: Vec<PathBuf>,
    done: AtomicU64,
    failed: AtomicU64,
    bytes: AtomicU64,
    stop: AtomicBool,
}

impl State {
    /// Робить семпли по колу, доки не скажуть зупинитися.
    fn work(&self, vips: &Vips, number: usize) {
        let mut index = number;
        while !self.stop.load(Ordering::Relaxed) {
            let path = &self.files[index % self.files.len()];
            match vips.sample(path) {
                Some(bytes) => {
                    self.done.fetch_add(1, Ordering::Relaxed);
                    self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
                }
                None => {
                    self.failed.fetch_add(1, Ordering::Relaxed);
                }
            }
            index += 1;
        }

        // Нитка не libvips-ова, тож її ресурси звільняємо самі.
        vips.thread_shutdown();
    }
}

/// Потрібні точки входу libvips і системного GLib.
struct Vips {
    /// Бібліотеку тримаємо живою: з неї взято всі вказівники нижче.
    _library: libloading::Library,
    thumbnail: unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, ...) -> c_int,
    write_to_memory: unsafe extern "C" fn(*mut c_void, *mut usize) -> *mut c_void,
    error_buffer: unsafe extern "C" fn() -> *const c_char,
    error_clear: unsafe extern "C" fn(),
    thread_shutdown: unsafe extern "C" fn(),
    /// `g_object_unref` і `g_free` з процесу (тобто системний GLib, який привів GTK)
    /// і з самої libvips. Проба показує, що мішати їх не можна.
    object_unref: unsafe extern "C" fn(*mut c_void),
    own_object_unref: unsafe extern "C" fn(*mut c_void),
    own_free: unsafe extern "C" fn(*mut c_void),
    /// `g_type_name` з обох боків: ними звіряються реєстри GType.
    type_name_vips: unsafe extern "C" fn(usize) -> *const c_char,
    type_name_process: unsafe extern "C" fn(usize) -> *const c_char,
}

// Усе всередині — вказівники на функції й сама бібліотека; libvips після `vips_init`
// можна кликати з будь-якої нитки.
unsafe impl Send for Vips {}
unsafe impl Sync for Vips {}

impl Vips {
    /// Довантажує бібліотеку й ініціалізує її з головної нитки.
    ///
    /// `RTLD_LOCAL` лишає символи libvips поза загальною областю видимості, щоб GTK
    /// і далі брав системний GLib. `RTLD_DEEPBIND` змушує саму libvips брати свої
    /// визначення першими; `VIPS_DEEPBIND=off` вимикає його для порівняння.
    fn load(path: &Path) -> Result<Self, String> {
        let deep = std::env::var("VIPS_DEEPBIND").as_deref() != Ok("off");
        let mut flags = libloading::os::unix::RTLD_NOW | libloading::os::unix::RTLD_LOCAL;
        if deep {
            // glibc dlfcn.h: RTLD_DEEPBIND = 0x00008.
            flags |= 0x0000_8;
        }
        println!("RTLD_DEEPBIND: {}", if deep { "так" } else { "ні" });

        // SAFETY: шлях веде до бібліотеки, з якою йде програма; жодних конструкторів, крім GLib-івських, вона не запускає.
        let library = unsafe { libloading::os::unix::Library::open(Some(path), flags) }
            .map(libloading::Library::from)
            .map_err(|e| e.to_string())?;

        unsafe {
            let init: libloading::Symbol<unsafe extern "C" fn(*const c_char) -> c_int> =
                library.get(b"vips_init\0").map_err(|e| e.to_string())?;
            let name = CString::new("collection-viewer-prototype").map_err(|e| e.to_string())?;
            if init(name.as_ptr()) != 0 {
                return Err(String::from("vips_init повернув помилку"));
            }

            // Паралелимо самі, по файлах.
            let concurrency: libloading::Symbol<unsafe extern "C" fn(c_int)> = library
                .get(b"vips_concurrency_set\0")
                .map_err(|e| e.to_string())?;
            concurrency(1);

            // Кеш операцій libvips: типово ввімкнений. Для індексатора він некорисний —
            // кожен файл обробляється раз, — тож проба міряє пам'ять і з ним, і без нього.
            if std::env::var("VIPS_CACHE").as_deref() != Ok("on") {
                let cache_max: libloading::Symbol<unsafe extern "C" fn(c_int)> = library
                    .get(b"vips_cache_set_max\0")
                    .map_err(|e| e.to_string())?;
                cache_max(0);
                let cache_mem: libloading::Symbol<unsafe extern "C" fn(usize)> = library
                    .get(b"vips_cache_set_max_mem\0")
                    .map_err(|e| e.to_string())?;
                cache_mem(0);
                println!("кеш операцій libvips: вимкнено");
            } else {
                println!("кеш операцій libvips: типовий");
            }

            Ok(Self {
                thumbnail: *library
                    .get(b"vips_thumbnail\0")
                    .map_err(|e| e.to_string())?,
                write_to_memory: *library
                    .get(b"vips_image_write_to_memory\0")
                    .map_err(|e| e.to_string())?,
                error_buffer: *library
                    .get(b"vips_error_buffer\0")
                    .map_err(|e| e.to_string())?,
                error_clear: *library
                    .get(b"vips_error_clear\0")
                    .map_err(|e| e.to_string())?,
                thread_shutdown: *library
                    .get(b"vips_thread_shutdown\0")
                    .map_err(|e| e.to_string())?,
                object_unref: from_process(c"g_object_unref")?,
                own_object_unref: *library
                    .get(b"g_object_unref\0")
                    .map_err(|e| e.to_string())?,
                own_free: *library.get(b"g_free\0").map_err(|e| e.to_string())?,
                type_name_vips: *library.get(b"g_type_name\0").map_err(|e| e.to_string())?,
                type_name_process: from_process(c"g_type_name")?,
                _library: library,
            })
        }
    }

    /// Семпл 32×32 з оригіналу; повертає його розмір у байтах.
    fn sample(&self, path: &Path) -> Option<usize> {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        let mut image: *mut c_void = std::ptr::null_mut();

        // SAFETY: `path` і `image` живі до кінця виклику; змінний список аргументів закінчується
        // NULL.
        let code = unsafe {
            (self.thumbnail)(
                name.as_ptr(),
                &raw mut image,
                SAMPLE_SIZE,
                c"height".as_ptr(),
                SAMPLE_SIZE,
                c"size".as_ptr(),
                VIPS_SIZE_FORCE,
                std::ptr::null::<c_char>(),
            )
        };
        if code != 0 || image.is_null() {
            // SAFETY: буфер помилок належить libvips і живе до наступного виклику.
            unsafe {
                let message = CStr::from_ptr((self.error_buffer)());
                if !message.to_bytes().is_empty() {
                    eprintln!("{}: {}", path.display(), message.to_string_lossy().trim());
                }
                (self.error_clear)();
            }
            return None;
        }

        // SAFETY: образ і пам'ять створила libvips, тож і звільняє їх вона сама —
        // власними `g_object_unref` і `g_free`, а не системними.
        unsafe {
            let mut size: usize = 0;
            let bytes = (self.write_to_memory)(image, &raw mut size);
            (self.own_object_unref)(image);
            if bytes.is_null() {
                return None;
            }
            (self.own_free)(bytes);
            Some(size)
        }
    }

    /// Каже, у чиєму реєстрі GType живуть образи libvips.
    ///
    /// `GTypeInstance` починається з вказівника на клас, а клас — з номера типу. Якщо
    /// обидва GLib дають тому самому номеру ту саму назву, реєстр спільний, і образ,
    /// створений libvips, можна звільняти системним `g_object_unref`.
    fn report_registry(&self, path: &Path) {
        let Some(image) = self.image(path) else {
            println!("реєстр: образ не створився, перевірити не вийшло");
            return;
        };

        // SAFETY: образ живий; читаємо два перші вказівники його структури.
        let kind = unsafe {
            let class = *image.cast::<*const usize>();
            *class
        };
        let ours = self.type_name(self.type_name_vips, kind);
        let theirs = self.type_name(self.type_name_process, kind);
        println!("реєстр GType: libvips каже {ours:?}, процес каже {theirs:?}");

        // SAFETY: тут навмисно системний `g_object_unref` — саме його проба й перевіряє.
        unsafe { (self.object_unref)(image) };
    }

    /// Назва типу через вказану точку входу.
    fn type_name(
        &self,
        name_of: unsafe extern "C" fn(usize) -> *const c_char,
        kind: usize,
    ) -> String {
        // SAFETY: номер типу взято з живого образу.
        unsafe {
            let name = name_of(kind);
            if name.is_null() {
                return String::from("<немає>");
            }
            CStr::from_ptr(name).to_string_lossy().into_owned()
        }
    }

    /// Образ 32×32 без звільнення: потрібен лише для перевірки реєстру.
    fn image(&self, path: &Path) -> Option<*mut c_void> {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        let mut image: *mut c_void = std::ptr::null_mut();
        // SAFETY: той самий виклик, що й у `sample`.
        let code = unsafe {
            (self.thumbnail)(
                name.as_ptr(),
                &raw mut image,
                SAMPLE_SIZE,
                c"height".as_ptr(),
                SAMPLE_SIZE,
                c"size".as_ptr(),
                VIPS_SIZE_FORCE,
                std::ptr::null::<c_char>(),
            )
        };
        (code == 0 && !image.is_null()).then_some(image)
    }

    /// Звільняє ресурси libvips у поточній нитці.
    fn thread_shutdown(&self) {
        // SAFETY: кличеться з тієї самої нитки, яка працювала з libvips, в її кінці.
        unsafe { (self.thread_shutdown)() };
    }
}

/// Символ так, як його бачить процес: виграє той, хто завантажився раніше.
unsafe fn from_process<T: Copy>(name: &CStr) -> Result<T, String> {
    // SAFETY: `RTLD_DEFAULT` на glibc — це NULL; шукаємо серед уже завантаженого.
    let address = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
    if address.is_null() {
        return Err(format!("{} немає в процесі", name.to_string_lossy()));
    }
    // SAFETY: тип задає викликач за сигнатурою GLib.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&address) })
}

/// Каже, з якого файла взявся кожен спільний символ.
fn report_symbols(vips: &Vips) {
    for name in [c"g_object_unref", c"g_free", c"g_type_name", c"g_malloc"] {
        println!(
            "{:<16} процес: {:<60} libvips: {}",
            name.to_string_lossy(),
            origin_in_process(name).unwrap_or_else(|| String::from("немає")),
            origin_in_library(vips, name).unwrap_or_else(|| String::from("немає")),
        );
    }
}

fn origin_in_process(name: &CStr) -> Option<String> {
    // SAFETY: обидві функції libc працюють з уже завантаженими об'єктами.
    unsafe {
        let address = dlsym(std::ptr::null_mut(), name.as_ptr());
        file_of(address)
    }
}

fn origin_in_library(vips: &Vips, name: &CStr) -> Option<String> {
    // SAFETY: шукаємо в області видимості самої libvips.
    unsafe {
        let symbol: libloading::Symbol<*mut c_void> =
            vips._library.get(name.to_bytes_with_nul()).ok()?;
        file_of(*symbol)
    }
}

unsafe fn file_of(address: *mut c_void) -> Option<String> {
    if address.is_null() {
        return None;
    }
    let mut info = DlInfo {
        file_name: std::ptr::null(),
        base: std::ptr::null_mut(),
        symbol_name: std::ptr::null(),
        symbol_address: std::ptr::null_mut(),
    };
    // SAFETY: `info` живе до кінця виклику, адреса взята з dlsym.
    unsafe {
        if dladdr(address, &raw mut info) == 0 || info.file_name.is_null() {
            return None;
        }
        Some(
            CStr::from_ptr(info.file_name)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

#[repr(C)]
struct DlInfo {
    file_name: *const c_char,
    base: *mut c_void,
    symbol_name: *const c_char,
    symbol_address: *mut c_void,
}

unsafe extern "C" {
    fn malloc_trim(pad: usize) -> c_int;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dladdr(address: *mut c_void, info: *mut DlInfo) -> c_int;
}

/// Скільки пам'яті процес тримає зараз.
fn resident_megabytes() -> u64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/statm") else {
        return 0;
    };
    text.split_whitespace()
        .nth(1)
        .and_then(|pages| pages.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4096 / (1024 * 1024))
}

/// Зображення в теці, на глибину до трьох рівнів.
fn images_in(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![(directory.to_path_buf(), 0_u32)];

    while let Some((directory, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 && !path.ends_with(".collection") {
                    pending.push((path, depth + 1));
                }
                continue;
            }
            let extension = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if matches!(extension.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif") {
                found.push(path);
            }
        }
    }

    found
}
