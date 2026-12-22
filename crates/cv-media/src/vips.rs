//! libvips: завантаження бібліотеки й виклики її функцій.
//!
//! У бібліотеки власний `GLib`, окремий від системного, тож усе, що вона створила, звільняють
//! її ж `g_object_unref` і `g_free`.

#![allow(unsafe_code)]

use std::cell::OnceCell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

use crate::error::{Error, Result};
use cv_core::beside;

const FILE_NAME: &str = "libvips.so.42";
/// `dlfcn.h`: бібліотека бере свої символи раніше за чужі. Інакше її `GLib` узяв би дані
/// системного, з якого виріс GTK.
const RTLD_DEEPBIND: c_int = 0x8;

// Значення переліків із заголовків libvips 8.18.
const FORMAT_UCHAR: c_int = 0;
const ACCESS_SEQUENTIAL: c_int = 1;
const KEEP_NONE: c_int = 0;
const KEEP_ICC: c_int = 8;
const TRUE: c_int = 1;

/// Як зображення лягає у квадрат.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Fit {
    /// Вписується, зберігаючи пропорції.
    Inside = 0,
    /// Те саме, але менше за квадрат лишається як є.
    Shrunk = 2,
    /// Займає його весь.
    Whole = 3,
}

/// Простір кольорів.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Space {
    Gray = 1,
    Srgb = 22,
}

/// Читач файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loader {
    Jpeg,
    Png,
    Other,
}

type Object = *mut c_void;
/// Операція, що читає файл: `f(назва, &результат, …, NULL)`.
type FromFile = unsafe extern "C" fn(*const c_char, *mut Object, ...) -> c_int;
/// Операція над образом: `f(образ, &результат, …, NULL)`.
type Unary = unsafe extern "C" fn(Object, *mut Object, ...) -> c_int;
/// Операція над образом з одним обов'язковим числом.
type UnaryInt = unsafe extern "C" fn(Object, *mut Object, c_int, ...) -> c_int;
type Save = unsafe extern "C" fn(Object, *mut *mut c_void, *mut usize, ...) -> c_int;
type Get = unsafe extern "C" fn(Object) -> c_int;

/// Кінець списку необов'язкових параметрів.
const END: *const c_char = null();

/// Функції завантаженої бібліотеки.
pub(crate) struct Vips {
    thumbnail: unsafe extern "C" fn(*const c_char, *mut Object, c_int, ...) -> c_int,
    thumbnail_image: UnaryInt,
    colourspace: UnaryInt,
    cast: UnaryInt,
    flatten: Unary,
    resize: unsafe extern "C" fn(Object, *mut Object, f64, ...) -> c_int,
    extract_band: UnaryInt,
    extract_area:
        unsafe extern "C" fn(Object, *mut Object, c_int, c_int, c_int, c_int, ...) -> c_int,
    jpegload: FromFile,
    new_from_file: unsafe extern "C" fn(*const c_char, ...) -> Object,
    find_load: unsafe extern "C" fn(*const c_char) -> *const c_char,
    copy_memory: unsafe extern "C" fn(Object) -> Object,
    write_to_memory: unsafe extern "C" fn(Object, *mut usize) -> *mut c_void,
    jpegsave: Save,
    pngsave: Save,
    has_alpha: Get,
    width: Get,
    height: Get,
    bands: Get,
    format: Get,
    array_double: unsafe extern "C" fn(*const f64, c_int) -> *mut c_void,
    area_unref: unsafe extern "C" fn(*mut c_void),
    error_buffer_copy: unsafe extern "C" fn() -> *mut c_char,
    thread_shutdown: unsafe extern "C" fn(),
    object_unref: unsafe extern "C" fn(Object),
    free: unsafe extern "C" fn(*mut c_void),
}

impl fmt::Debug for Vips {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Vips").finish_non_exhaustive()
    }
}

/// Образ libvips.
#[derive(Debug)]
pub(crate) struct Image {
    /// Не NULL; посилання на образ — наше.
    object: Object,
    vips: &'static Vips,
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: посилання на образ — наше, і воно останній раз потрібне тут.
        unsafe { (self.vips.object_unref)(self.object) };
    }
}

/// Звільняє те, що libvips тримає для окремого потоку, коли він закінчується: для потоків,
/// яких вона не створювала сама, це має зробити програма.
struct ThreadGuard(&'static Vips);

impl Drop for ThreadGuard {
    fn drop(&mut self) {
        // SAFETY: потік закінчується, образів у ньому вже немає.
        unsafe { (self.0.thread_shutdown)() };
    }
}

thread_local! {
    static THREAD: OnceCell<ThreadGuard> = const { OnceCell::new() };
}

impl Vips {
    /// Бібліотека, завантажена один раз на всю програму. Потік, що її взяв, прибере за собою.
    pub(crate) fn load() -> Result<&'static Self> {
        static VIPS: OnceLock<std::result::Result<Vips, String>> = OnceLock::new();
        let vips = VIPS
            .get_or_init(Self::open)
            .as_ref()
            .map_err(|message| Error::Library(message.clone()))?;
        THREAD.with(|guard| {
            guard.get_or_init(|| ThreadGuard(vips));
        });
        Ok(vips)
    }

    fn open() -> std::result::Result<Self, String> {
        let path = beside::library(FILE_NAME).map_err(|error| error.to_string())?;
        // SAFETY: це libvips, яка йде разом із програмою; завантаження лише готує її дані.
        let library = unsafe { Library::open(Some(&path), RTLD_NOW | RTLD_LOCAL | RTLD_DEEPBIND) }
            .map_err(|error| error.to_string())?;
        // Вивантажувати її не можна: після неї лишилися б її потоки.
        let library = ManuallyDrop::new(library);

        let vips = Self {
            thumbnail: symbol(&library, c"vips_thumbnail")?,
            thumbnail_image: symbol(&library, c"vips_thumbnail_image")?,
            colourspace: symbol(&library, c"vips_colourspace")?,
            cast: symbol(&library, c"vips_cast")?,
            flatten: symbol(&library, c"vips_flatten")?,
            resize: symbol(&library, c"vips_resize")?,
            extract_band: symbol(&library, c"vips_extract_band")?,
            extract_area: symbol(&library, c"vips_extract_area")?,
            jpegload: symbol(&library, c"vips_jpegload")?,
            new_from_file: symbol(&library, c"vips_image_new_from_file")?,
            find_load: symbol(&library, c"vips_foreign_find_load")?,
            copy_memory: symbol(&library, c"vips_image_copy_memory")?,
            write_to_memory: symbol(&library, c"vips_image_write_to_memory")?,
            jpegsave: symbol(&library, c"vips_jpegsave_buffer")?,
            pngsave: symbol(&library, c"vips_pngsave_buffer")?,
            has_alpha: symbol(&library, c"vips_image_hasalpha")?,
            width: symbol(&library, c"vips_image_get_width")?,
            height: symbol(&library, c"vips_image_get_height")?,
            bands: symbol(&library, c"vips_image_get_bands")?,
            format: symbol(&library, c"vips_image_get_format")?,
            array_double: symbol(&library, c"vips_array_double_new")?,
            area_unref: symbol(&library, c"vips_area_unref")?,
            error_buffer_copy: symbol(&library, c"vips_error_buffer_copy")?,
            thread_shutdown: symbol(&library, c"vips_thread_shutdown")?,
            object_unref: symbol(&library, c"g_object_unref")?,
            free: symbol(&library, c"g_free")?,
        };

        let init: unsafe extern "C" fn(*const c_char) -> c_int = symbol(&library, c"vips_init")?;
        let set_concurrency: unsafe extern "C" fn(c_int) =
            symbol(&library, c"vips_concurrency_set")?;
        let set_cache: unsafe extern "C" fn(c_int) = symbol(&library, c"vips_cache_set_max")?;
        // SAFETY: `OnceLock` пускає сюди один потік, і до цього бібліотеку ніхто не кликав.
        unsafe {
            // Буфери зображень malloc бере прямо в системи й одразу їй повертає. Інакше glibc
            // після першого звільненого великого блоку сам піднімає обидва пороги, і буфери всіх
            // потоків осідають в аренах: після 1500 фото лишалося 800 МБ замість 50.
            libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
            libc::mallopt(libc::M_TRIM_THRESHOLD, 1 << 17);
            if init(c"collection-viewer".as_ptr()) != 0 {
                return Err(vips.take_message());
            }
            // Файли й так обробляються паралельно, кожен раз.
            set_concurrency(1);
            set_cache(0);
        }
        Ok(vips)
    }

    // ---- Читання файлів ----

    /// Зображення файла, зменшене до квадрата зі стороною `side`, з урахуванням повороту з EXIF.
    pub(crate) fn thumbnail(&'static self, path: &Path, side: c_int, fit: Fit) -> Result<Image> {
        self.resized(path, (side, side), fit)
    }

    /// Зображення файла, розтягнуте до розміру `width`×`height`.
    #[cfg(test)]
    pub(crate) fn stretched(
        &'static self,
        path: &Path,
        width: c_int,
        height: c_int,
    ) -> Result<Image> {
        self.resized(path, (width, height), Fit::Whole)
    }

    fn resized(
        &'static self,
        path: &Path,
        (width, height): (c_int, c_int),
        fit: Fit,
    ) -> Result<Image> {
        let name = c_path(path)?;
        // SAFETY: назва жива, за кожною назвою параметра йде ціле число, список закінчує NULL.
        self.made(|out| unsafe {
            (self.thumbnail)(
                name.as_ptr(),
                out,
                width,
                c"height".as_ptr(),
                height,
                c"size".as_ptr(),
                fit as c_int,
                END,
            )
        })
    }

    /// Яким читачем libvips читає файл.
    pub(crate) fn loader(&self, path: &Path) -> Result<Loader> {
        let name = c_path(path)?;
        // SAFETY: назва живе до кінця виклику.
        let class = unsafe { (self.find_load)(name.as_ptr()) };
        if class.is_null() {
            return Err(self.failed());
        }
        // SAFETY: не NULL; libvips повертає назву класу, яка живе завжди.
        let class = unsafe { CStr::from_ptr(class) };
        Ok(match class.to_bytes() {
            // Фото Ultra HDR читається як звичайний JPEG: точки ті самі, а його власний
            // читач повільніший.
            b"VipsForeignLoadJpegFile" | b"VipsForeignLoadUhdrFile" => Loader::Jpeg,
            b"VipsForeignLoadPngFile" => Loader::Png,
            _ => Loader::Other,
        })
    }

    /// JPEG, який під час декодування зменшується у `shrink` разів: 1, 2, 4 або 8. Точки
    /// читаються, лише коли знадобляться, і тільки підряд.
    pub(crate) fn jpeg(&'static self, path: &Path, shrink: c_int) -> Result<Image> {
        let name = c_path(path)?;
        // SAFETY: назва жива, за кожною назвою параметра йде ціле число, список закінчує NULL.
        self.made(|out| unsafe {
            (self.jpegload)(
                name.as_ptr(),
                out,
                c"shrink".as_ptr(),
                shrink,
                c"access".as_ptr(),
                ACCESS_SEQUENTIAL,
                c"revalidate".as_ptr(),
                TRUE,
                END,
            )
        })
    }

    /// Будь-яке зображення; точки читаються, лише коли знадобляться, і тільки підряд.
    pub(crate) fn any(&'static self, path: &Path) -> Result<Image> {
        let name = c_path(path)?;
        // SAFETY: те саме.
        let object = unsafe {
            (self.new_from_file)(
                name.as_ptr(),
                c"access".as_ptr(),
                ACCESS_SEQUENTIAL,
                c"revalidate".as_ptr(),
                TRUE,
                END,
            )
        };
        self.owned(object)
    }

    // ---- Результати викликів ----

    /// Образ, який операція кладе за вказівником; ненульовий код — помилка.
    fn made(&'static self, operation: impl FnOnce(*mut Object) -> c_int) -> Result<Image> {
        let mut object = null_mut();
        if operation(&raw mut object) != 0 {
            return Err(self.failed());
        }
        self.owned(object)
    }

    /// Образ, посилання на який передала нам libvips; NULL — помилка.
    fn owned(&'static self, object: Object) -> Result<Image> {
        if object.is_null() {
            return Err(self.failed());
        }
        Ok(Image { object, vips: self })
    }

    /// Файл, який операція запису кладе за вказівниками; ненульовий код — помилка.
    fn saved(
        &self,
        operation: impl FnOnce(*mut *mut c_void, *mut usize) -> c_int,
    ) -> Result<Vec<u8>> {
        let (mut bytes, mut length) = (null_mut(), 0);
        if operation(&raw mut bytes, &raw mut length) != 0 {
            return Err(self.failed());
        }
        self.take(bytes, length)
    }

    /// Копія пам'яті, яку віддала нам libvips; саму пам'ять звільняє. NULL — помилка.
    fn take(&self, bytes: *mut c_void, length: usize) -> Result<Vec<u8>> {
        if bytes.is_null() {
            return Err(self.failed());
        }
        // SAFETY: libvips віддала рівно `length` байтів і більше їх не чіпає.
        unsafe {
            let copy = std::slice::from_raw_parts(bytes.cast::<u8>(), length).to_vec();
            (self.free)(bytes);
            Ok(copy)
        }
    }

    fn failed(&self) -> Error {
        Error::Image(self.take_message())
    }

    /// Пояснення помилки. Буфер один на всі потоки, тож у ньому може бути й чуже.
    fn take_message(&self) -> String {
        // SAFETY: функція віддає рядок, який звільняємо ми, і чистить буфер.
        unsafe {
            let message = (self.error_buffer_copy)();
            if message.is_null() {
                return String::new();
            }
            let copy = CStr::from_ptr(message).to_string_lossy().trim().to_owned();
            (self.free)(message.cast());
            copy
        }
    }
}

impl Image {
    pub(crate) fn has_alpha(&self) -> bool {
        self.get(self.vips.has_alpha) != 0
    }

    /// Скільки в точки чисел: один колір чи три, з прозорістю чи без.
    pub(crate) fn bands(&self) -> c_int {
        self.get(self.vips.bands)
    }

    pub(crate) fn size(&self) -> (c_int, c_int) {
        (self.get(self.vips.width), self.get(self.vips.height))
    }

    fn get(&self, what: Get) -> c_int {
        // SAFETY: образ живий, а функція лише читає його заголовок.
        unsafe { what(self.object) }
    }

    /// Файл JPEG.
    pub(crate) fn to_jpeg(&self, quality: c_int) -> Result<Vec<u8>> {
        // SAFETY: образ живий, за назвою параметра йде ціле число, список закінчує NULL.
        self.vips.saved(|bytes, length| unsafe {
            (self.vips.jpegsave)(self.object, bytes, length, c"Q".as_ptr(), quality, END)
        })
    }

    /// Файл JPEG, у якому лишаються тільки точки.
    pub(crate) fn to_bare_jpeg(&self, quality: c_int) -> Result<Vec<u8>> {
        // SAFETY: те саме.
        self.vips.saved(|bytes, length| unsafe {
            (self.vips.jpegsave)(
                self.object,
                bytes,
                length,
                c"Q".as_ptr(),
                quality,
                c"keep".as_ptr(),
                KEEP_NONE,
                END,
            )
        })
    }

    /// Файл PNG; з описового в ньому лишається тільки профіль кольорів.
    pub(crate) fn to_png(&self) -> Result<Vec<u8>> {
        // SAFETY: те саме.
        self.vips.saved(|bytes, length| unsafe {
            (self.vips.pngsave)(self.object, bytes, length, c"keep".as_ptr(), KEEP_ICC, END)
        })
    }

    /// Усі точки підряд.
    pub(crate) fn to_pixels(&self) -> Result<Vec<u8>> {
        let mut length = 0;
        // SAFETY: образ живий; пам'ять, яку повернено, забирає `take`.
        let bytes = unsafe { (self.vips.write_to_memory)(self.object, &raw mut length) };
        self.vips.take(bytes, length)
    }

    /// Те саме, вже прочитане й декодоване.
    pub(crate) fn in_memory(&self) -> Result<Self> {
        // SAFETY: образ живий.
        self.vips
            .owned(unsafe { (self.vips.copy_memory)(self.object) })
    }

    pub(crate) fn thumbnail(&self, side: c_int, fit: Fit) -> Result<Self> {
        // SAFETY: образ живий, за кожною назвою параметра йде ціле число, список закінчує NULL.
        self.vips.made(|out| unsafe {
            (self.vips.thumbnail_image)(
                self.object,
                out,
                side,
                c"height".as_ptr(),
                side,
                c"size".as_ptr(),
                fit as c_int,
                END,
            )
        })
    }

    /// Зменшене чи збільшене у `scale` разів.
    pub(crate) fn scaled(&self, scale: f64) -> Result<Self> {
        // SAFETY: образ живий, список параметрів закінчує NULL.
        self.vips
            .made(|out| unsafe { (self.vips.resize)(self.object, out, scale, END) })
    }

    /// Квадрат зі стороною `side`, лівий верхній кут якого — (`left`, `top`).
    pub(crate) fn square(&self, (left, top): (c_int, c_int), side: c_int) -> Result<Self> {
        // SAFETY: те саме.
        self.vips.made(|out| unsafe {
            (self.vips.extract_area)(self.object, out, left, top, side, side, END)
        })
    }

    /// Не більше трьох смуг: самі кольори.
    pub(crate) fn in_three_bands(self) -> Result<Self> {
        if self.bands() <= 3 {
            return Ok(self);
        }
        let count: c_int = 3;
        // SAFETY: те саме; за назвою параметра йде ціле число.
        self.vips.made(|out| unsafe {
            (self.vips.extract_band)(self.object, out, 0, c"n".as_ptr(), count, END)
        })
    }

    pub(crate) fn in_space(&self, space: Space) -> Result<Self> {
        // SAFETY: образ живий, список параметрів закінчує NULL.
        self.vips
            .made(|out| unsafe { (self.vips.colourspace)(self.object, out, space as c_int, END) })
    }

    /// Прозорі місця — на білому тлі.
    pub(crate) fn on_white(self) -> Result<Self> {
        if !self.has_alpha() {
            return Ok(self);
        }
        let white = [255.0; 3];
        // SAFETY: масив копіюється, а копія звільняється після операції; образ живий, список
        // параметрів закінчує NULL.
        unsafe {
            let background = (self.vips.array_double)(white.as_ptr(), 3);
            let flat = self.vips.made(|out| {
                (self.vips.flatten)(self.object, out, c"background".as_ptr(), background, END)
            });
            (self.vips.area_unref)(background);
            flat
        }
    }

    pub(crate) fn in_eight_bits(self) -> Result<Self> {
        if self.get(self.vips.format) == FORMAT_UCHAR {
            return Ok(self);
        }
        // SAFETY: образ живий, список параметрів закінчує NULL.
        self.vips
            .made(|out| unsafe { (self.vips.cast)(self.object, out, FORMAT_UCHAR, END) })
    }
}

/// Символ бібліотеки за назвою; тип задає поле, куди його кладуть.
fn symbol<T: Copy>(library: &Library, name: &CStr) -> std::result::Result<T, String> {
    // SAFETY: типи полів `Vips` повторюють оголошення в заголовках libvips і `GLib`.
    let symbol = unsafe { library.get::<T>(name) };
    symbol
        .map(|symbol| *symbol)
        .map_err(|error| error.to_string())
}

fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|error| Error::Image(error.to_string()))
}
