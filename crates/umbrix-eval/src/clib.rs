//! Functions of C libraries: `externo "libm" { accion cos(x: float) -> float }`.
//!
//! The calling conventions supported here put whole numbers and floats in separate groups of
//! registers, so one kind of call serves every combination of them. Nothing can check that a
//! declaration is the real one: a wrong one may read or write anywhere, so what can be
//! checked is (the number of arguments, their types and ranges, and who made a pointer).

use crate::remote::Remote;
use crate::value::Value;
use std::cell::RefCell;
#[cfg(unix)]
use std::ffi::c_int;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

/// Arguments that a function can take.
const MAX_ARGS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Num {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum CType {
    Num(Num),
    Bool,
    Text { optional: bool },
    Pointer,
    /// The address of the first number of a list, which C may change.
    Buffer(Num),
    Void,
}

impl Num {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "int8" => Self::I8,
            "int16" => Self::I16,
            // The `int` of C has 32 bits in every system that Umbrix supports.
            "int" | "int32" => Self::I32,
            "int64" => Self::I64,
            "uint8" => Self::U8,
            "uint16" => Self::U16,
            "uint32" => Self::U32,
            "uint64" => Self::U64,
            "float32" => Self::F32,
            "float" => Self::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::I64 | Self::U64 | Self::F64 => 8,
        }
    }

    fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    fn name(self) -> &'static str {
        match self {
            Self::I8 => "int8",
            Self::I16 => "int16",
            Self::I32 => "int",
            Self::I64 => "int64",
            Self::U8 => "uint8",
            Self::U16 => "uint16",
            Self::U32 => "uint32",
            Self::U64 => "uint64",
            Self::F32 => "float32",
            Self::F64 => "float",
        }
    }

    /// The bits of a value as this type, in a whole register.
    fn bits(self, v: &Value) -> Result<u64, String> {
        if self.is_float() {
            let n = match v {
                Value::Float(n) => *n,
                Value::Int(n) => *n as f64,
                other => return Err(format!("espera un número, no '{}'", other.type_name())),
            };
            return Ok(match self {
                Self::F32 => u64::from((n as f32).to_bits()),
                _ => n.to_bits(),
            });
        }
        let Value::Int(n) = v else {
            return Err(format!("espera 'int', no '{}'", v.type_name()));
        };
        let n = *n;
        let fits = match self {
            Self::I8 => i8::try_from(n).is_ok(),
            Self::I16 => i16::try_from(n).is_ok(),
            Self::I32 => i32::try_from(n).is_ok(),
            Self::U8 => u8::try_from(n).is_ok(),
            Self::U16 => u16::try_from(n).is_ok(),
            Self::U32 => u32::try_from(n).is_ok(),
            Self::U64 => n >= 0,
            _ => true,
        };
        if !fits {
            return Err(format!("{} no cabe en un '{}' de C", n, self.name()));
        }
        // With its sign in the whole register, as some systems expect.
        Ok(n as u64)
    }

    fn value(self, bits: u64) -> Result<Value, String> {
        Ok(match self {
            Self::I8 => Value::Int((bits as i8).into()),
            Self::I16 => Value::Int((bits as i16).into()),
            Self::I32 => Value::Int((bits as i32).into()),
            Self::I64 => Value::Int(bits as i64),
            Self::U8 => Value::Int((bits as u8).into()),
            Self::U16 => Value::Int((bits as u16).into()),
            Self::U32 => Value::Int((bits as u32).into()),
            Self::U64 => match i64::try_from(bits) {
                Ok(n) => Value::Int(n),
                Err(_) => return Err(format!("{} no cabe en un 'int' de Umbrix", bits)),
            },
            Self::F32 => Value::Float(f32::from_bits(bits as u32).into()),
            Self::F64 => Value::Float(f64::from_bits(bits)),
        })
    }
}

impl CType {
    fn read(text: &str) -> Option<Self> {
        Some(match text {
            "void" => Self::Void,
            "bool" => Self::Bool,
            "text" => Self::Text { optional: false },
            "text?" => Self::Text { optional: true },
            "puntero" => Self::Pointer,
            other => match other.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
                Some(inside) => Self::Buffer(Num::named(inside)?),
                None => Self::Num(Num::named(other)?),
            },
        })
    }

    fn is_float(self) -> bool {
        matches!(self, Self::Num(n) if n.is_float())
    }
}

/// `"float,int->float"`
fn read_signature(text: &str) -> Option<(Vec<CType>, CType)> {
    let (args, gives) = text.split_once("->")?;
    let args = args
        .split(',')
        .filter(|a| !a.is_empty())
        .map(|a| CType::read(a).filter(|t| *t != CType::Void))
        .collect::<Option<Vec<_>>>()?;
    let gives = CType::read(gives).filter(|t| !matches!(t, CType::Buffer(_)))?;
    Some((args, gives))
}

// ---------- Calls ----------

/// The arguments by the place where they travel.
#[derive(Default)]
struct Packed {
    whole: Vec<u64>,
    floats: Vec<u64>,
    /// In the order they are written, for the systems that count them together.
    #[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
    all: Vec<(u64, bool)>,
}

/// How many arguments of each group fit in registers.
#[cfg(all(target_arch = "x86_64", not(windows)))]
const REGISTERS: (usize, usize) = (6, 8);
#[cfg(all(target_arch = "aarch64", not(windows)))]
const REGISTERS: (usize, usize) = (8, 8);

/// Calls the function, and gives the whole or the float register with the result.
///
/// # Safety
/// `f` must be a function that takes these arguments.
#[cfg(all(any(target_arch = "x86_64", target_arch = "aarch64"), not(windows)))]
unsafe fn call(f: *mut c_void, packed: &Packed, gives_float: bool) -> Result<u64, String> {
    if packed.whole.len() > REGISTERS.0 || packed.floats.len() > REGISTERS.1 {
        return Err(format!(
            "En este equipo una función de C puede llevar hasta {} enteros, textos o punteros y {} decimales",
            REGISTERS.0, REGISTERS.1
        ));
    }
    let mut w = [0u64; 8];
    let mut d = [0f64; 8];
    w[..packed.whole.len()].copy_from_slice(&packed.whole);
    for (to, bits) in d.iter_mut().zip(&packed.floats) {
        *to = f64::from_bits(*bits);
    }
    // What is left over in registers is not seen by the function. A `float` of 32 bits is the
    // low half of its register.
    macro_rules! with_result {
        ($ret:ty) => {{
            #[cfg(target_arch = "x86_64")]
            type F = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, f64, f64, f64, f64, f64, f64, f64, f64) -> $ret;
            #[cfg(target_arch = "aarch64")]
            type F = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64, f64, f64, f64, f64, f64, f64, f64, f64) -> $ret;
            let f = std::mem::transmute::<*mut c_void, F>(f);
            #[cfg(target_arch = "x86_64")]
            let out = f(w[0], w[1], w[2], w[3], w[4], w[5], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]);
            #[cfg(target_arch = "aarch64")]
            let out = f(w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]);
            out
        }};
    }
    Ok(if gives_float {
        with_result!(f64).to_bits()
    } else {
        with_result!(u64)
    })
}

/// Windows counts whole numbers and floats together: the first four go in registers, each in
/// the one of its group, and the rest in the stack.
///
/// # Safety
/// `f` must be a function that takes these arguments.
#[cfg(all(target_arch = "x86_64", windows))]
unsafe fn call(f: *mut c_void, packed: &Packed, gives_float: bool) -> Result<u64, String> {
    let mut a = [0u64; MAX_ARGS];
    let mut kind = 0;
    for (i, (bits, is_float)) in packed.all.iter().enumerate() {
        a[i] = *bits;
        if i < 4 && *is_float {
            kind |= 1 << i;
        }
    }
    let d = [f64::from_bits(a[0]), f64::from_bits(a[1]), f64::from_bits(a[2]), f64::from_bits(a[3])];
    macro_rules! one {
        ($ret:ty, $t0:ty, $t1:ty, $t2:ty, $t3:ty, $v0:expr, $v1:expr, $v2:expr, $v3:expr) => {{
            type F = unsafe extern "C" fn($t0, $t1, $t2, $t3, u64, u64, u64, u64, u64, u64, u64, u64) -> $ret;
            let f = std::mem::transmute::<*mut c_void, F>(f);
            f($v0, $v1, $v2, $v3, a[4], a[5], a[6], a[7], a[8], a[9], a[10], a[11])
        }};
    }
    macro_rules! each {
        ($ret:ty) => {
            match kind {
                0 => one!($ret, u64, u64, u64, u64, a[0], a[1], a[2], a[3]),
                1 => one!($ret, f64, u64, u64, u64, d[0], a[1], a[2], a[3]),
                2 => one!($ret, u64, f64, u64, u64, a[0], d[1], a[2], a[3]),
                3 => one!($ret, f64, f64, u64, u64, d[0], d[1], a[2], a[3]),
                4 => one!($ret, u64, u64, f64, u64, a[0], a[1], d[2], a[3]),
                5 => one!($ret, f64, u64, f64, u64, d[0], a[1], d[2], a[3]),
                6 => one!($ret, u64, f64, f64, u64, a[0], d[1], d[2], a[3]),
                7 => one!($ret, f64, f64, f64, u64, d[0], d[1], d[2], a[3]),
                8 => one!($ret, u64, u64, u64, f64, a[0], a[1], a[2], d[3]),
                9 => one!($ret, f64, u64, u64, f64, d[0], a[1], a[2], d[3]),
                10 => one!($ret, u64, f64, u64, f64, a[0], d[1], a[2], d[3]),
                11 => one!($ret, f64, f64, u64, f64, d[0], d[1], a[2], d[3]),
                12 => one!($ret, u64, u64, f64, f64, a[0], a[1], d[2], d[3]),
                13 => one!($ret, f64, u64, f64, f64, d[0], a[1], d[2], d[3]),
                14 => one!($ret, u64, f64, f64, f64, a[0], d[1], d[2], d[3]),
                _ => one!($ret, f64, f64, f64, f64, d[0], d[1], d[2], d[3]),
            }
        };
    }
    Ok(if gives_float { each!(f64).to_bits() } else { each!(u64) })
}

#[cfg(not(any(
    all(any(target_arch = "x86_64", target_arch = "aarch64"), not(windows)),
    all(target_arch = "x86_64", windows)
)))]
unsafe fn call(_: *mut c_void, _: &Packed, _: bool) -> Result<u64, String> {
    Err("Umbrix todavía no sabe llamar funciones de C en este procesador".into())
}

// ---------- Libraries ----------

#[cfg(unix)]
mod system {
    use super::*;

    extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }
    const RTLD_NOW: c_int = 2;

    pub fn open(name: &str) -> Result<*mut c_void, String> {
        let c_name = CString::new(name).map_err(|_| "el nombre no es válido")?;
        // SAFETY: the name is a valid C string. The library stays loaded for the rest of the
        // process, so its addresses never dangle.
        let library = unsafe { dlopen(c_name.as_ptr(), RTLD_NOW) };
        if !library.is_null() {
            return Ok(library);
        }
        // SAFETY: dlerror gives null or a text that lives until the next call.
        let why = unsafe { dlerror() };
        if why.is_null() {
            return Err("no se pudo abrir".into());
        }
        Err(unsafe { CStr::from_ptr(why) }.to_string_lossy().into_owned())
    }

    pub fn find(library: *mut c_void, name: &CStr) -> *mut c_void {
        // SAFETY: `library` came from dlopen and is never closed.
        unsafe { dlsym(library, name.as_ptr()) }
    }

    pub fn is_missing(why: &str) -> bool {
        // "no such file" in glibc and macOS, "Error loading shared library" in musl.
        why.contains("o such file") || why.contains("not found") || why.contains("Error loading")
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, reserved: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// The folder of the library itself, the one of `umbrix` and the ones of the system:
    /// never the current one, where someone may have left another with the same name.
    const FROM_PATH: u32 = 0x100 | 0x1000;
    const FROM_SYSTEM: u32 = 0x1000;

    pub fn open(name: &str) -> Result<*mut c_void, String> {
        let is_path = Path::new(name).is_absolute();
        let wide: Vec<u16> = std::ffi::OsStr::new(name).encode_wide().chain([0]).collect();
        let flags = if is_path { FROM_PATH } else { FROM_SYSTEM };
        // SAFETY: as in the other systems.
        let library = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
        if library.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(library)
    }

    pub fn find(library: *mut c_void, name: &CStr) -> *mut c_void {
        // SAFETY: `library` came from LoadLibraryExW and is never closed.
        unsafe { GetProcAddress(library, name.as_ptr()) }
    }

    pub fn is_missing(_: &str) -> bool {
        true
    }
}

#[cfg(not(any(unix, windows)))]
mod system {
    use super::*;

    pub fn open(_: &str) -> Result<*mut c_void, String> {
        Err("este sistema no tiene bibliotecas de C".into())
    }

    pub fn find(_: *mut c_void, _: &CStr) -> *mut c_void {
        std::ptr::null_mut()
    }

    pub fn is_missing(_: &str) -> bool {
        false
    }
}

/// Names that a library may have in this system. With a `/` it is a file, relative to the
/// folder of the program.
fn candidates(library: &str, base_dir: &Path) -> Vec<String> {
    let end = if cfg!(windows) {
        ".dll"
    } else if cfg!(target_os = "macos") {
        ".dylib"
    } else {
        ".so"
    };
    let has_end = |name: &str| name.contains(".so") || name.ends_with(".dll") || name.ends_with(".dylib");
    if library.contains(['/', '\\']) {
        let place: PathBuf = std::env::current_dir().unwrap_or_default().join(base_dir).join(library);
        let place = place.to_string_lossy().into_owned();
        return if has_end(library) { vec![place] } else { vec![format!("{}{}", place, end)] };
    }
    // The library of C itself is called differently everywhere.
    if matches!(library, "c" | "libc" | "m" | "libm") {
        if cfg!(windows) {
            return vec!["ucrtbase.dll".into(), "msvcrt.dll".into()];
        }
        if cfg!(target_os = "macos") {
            return vec!["/usr/lib/libSystem.B.dylib".into()];
        }
    }
    if has_end(library) {
        return vec![library.into()];
    }
    let plain = library.strip_prefix("lib").unwrap_or(library);
    let mut names = vec![format!("{}{}", library, end), format!("lib{}{}", plain, end)];
    if cfg!(target_os = "macos") {
        names.extend([format!("/usr/lib/lib{}.dylib", plain), format!("/opt/homebrew/lib/lib{}.dylib", plain)]);
    } else if !cfg!(windows) {
        // Without the packages for developers, only the name with its version exists.
        names.extend((0..30).rev().map(|n| format!("lib{}.so.{}", plain, n)));
    }
    names
}

/// Address of a function. Libraries are opened once and never closed.
fn find(library: &str, symbol: &str, base_dir: &Path) -> Result<*mut c_void, String> {
    static OPEN: Mutex<Vec<(PathBuf, String, usize)>> = Mutex::new(Vec::new());
    let c_symbol = CString::new(symbol).map_err(|_| format!("'{}' no es el nombre de una función", symbol))?;
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let known = open.iter().find(|(dir, name, _)| dir == base_dir && name == library);
    let handle = match known {
        Some((_, _, handle)) => *handle as *mut c_void,
        None => {
            let mut problem = None;
            let found = candidates(library, base_dir).into_iter().find_map(|name| {
                system::open(&name)
                    .map_err(|why| {
                        if !system::is_missing(&why) {
                            problem.get_or_insert(why);
                        }
                    })
                    .ok()
            });
            let Some(handle) = found else {
                return Err(match problem {
                    Some(why) => format!("No se pudo abrir la biblioteca de C '{}': {}", library, why),
                    None => format!(
                        "No se encontró la biblioteca de C '{}'. Instálala, o escribe la ruta de su archivo desde la carpeta del programa: \"./{}\"",
                        library, library
                    ),
                });
            };
            open.push((base_dir.to_path_buf(), library.to_string(), handle as usize));
            handle
        }
    };
    let address = system::find(handle, &c_symbol);
    if address.is_null() {
        return Err(format!("La biblioteca '{}' no tiene la función '{}'", library, symbol));
    }
    Ok(address)
}

// ---------- A wrong declaration ----------

/// Says which function broke the program, which otherwise ends without a word.
#[cfg(unix)]
mod watch {
    use super::*;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::Once;

    extern "C" {
        fn signal(number: c_int, action: usize) -> usize;
        fn write(file: c_int, data: *const c_void, count: usize) -> isize;
    }
    const SIGSEGV: c_int = 11;
    const SIGBUS: c_int = if cfg!(target_os = "linux") { 7 } else { 10 };

    /// Message for the function that is running, ending in zero.
    static RUNNING: AtomicPtr<c_char> = AtomicPtr::new(std::ptr::null_mut());

    extern "C" fn explain(number: c_int) {
        let message = RUNNING.load(Ordering::Relaxed);
        // SAFETY: only calls that a signal handler may use; the message lives while the
        // function runs. Going back repeats the mistake, now without this handler.
        unsafe {
            if !message.is_null() {
                write(2, message.cast(), CStr::from_ptr(message).count_bytes());
            }
            signal(number, 0);
        }
    }

    pub fn during<T>(library: &str, symbol: &str, work: impl FnOnce() -> T) -> T {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            // SAFETY: `explain` follows the rules of signal handlers.
            unsafe {
                signal(SIGSEGV, explain as extern "C" fn(c_int) as usize);
                signal(SIGBUS, explain as extern "C" fn(c_int) as usize);
            }
        });
        let message = format!(
            "\nLa función de C '{}' de '{}' usó memoria que no es suya, y el programa no puede seguir.\n  \
             ayuda: Compara su declaración en 'externo' con la documentación de la biblioteca: los tipos y el orden deben ser los mismos\n",
            symbol, library
        );
        let message = CString::new(message).unwrap_or_default();
        let before = RUNNING.swap(message.as_ptr().cast_mut(), Ordering::Relaxed);
        let out = work();
        RUNNING.store(before, Ordering::Relaxed);
        out
    }
}

#[cfg(not(unix))]
mod watch {
    pub fn during<T>(_: &str, _: &str, work: impl FnOnce() -> T) -> T {
        work()
    }
}

/// What C may change.
enum Origin {
    List(Rc<RefCell<Vec<Value>>>),
    Bytes(Rc<RefCell<Vec<u8>>>),
}

impl Origin {
    fn is(&self, v: &Value) -> bool {
        match (self, v) {
            (Self::List(a), Value::List(b)) => Rc::ptr_eq(a, b),
            (Self::Bytes(a), Value::Bytes(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Memory lent to C during a call.
struct Lent {
    origin: Origin,
    kind: Num,
    /// As 64-bit numbers, so it is aligned for any type.
    memory: Vec<u64>,
    count: usize,
}

impl Lent {
    fn new(origin: Origin, kind: Num) -> Result<Self, String> {
        let size = kind.size();
        let mut bytes = Vec::new();
        match &origin {
            Origin::Bytes(b) => bytes.extend_from_slice(&b.borrow()),
            Origin::List(list) => {
                for (i, v) in list.borrow().iter().enumerate() {
                    let bits = kind.bits(v).map_err(|e| format!("elemento {}: {}", i, e))?;
                    bytes.extend_from_slice(&bits.to_le_bytes()[..size]);
                }
            }
        }
        let count = bytes.len() / size;
        // One more zero at the end, for the functions that look for it.
        bytes.resize((bytes.len() + size).next_multiple_of(8), 0);
        let (words, _) = bytes.as_chunks::<8>();
        Ok(Self {
            origin,
            kind,
            memory: words.iter().map(|w| u64::from_ne_bytes(*w)).collect(),
            count,
        })
    }

    /// Takes back what C left there.
    fn give_back(self) -> Result<(), String> {
        let size = self.kind.size();
        let mut bytes: Vec<u8> = self.memory.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let list = match self.origin {
            Origin::List(list) => list,
            Origin::Bytes(b) => {
                bytes.truncate(self.count);
                *b.borrow_mut() = bytes;
                return Ok(());
            }
        };
        let items = bytes.chunks(size).take(self.count).map(|b| {
            let mut whole = [0u8; 8];
            whole[..size].copy_from_slice(b);
            self.kind.value(u64::from_le_bytes(whole))
        });
        *list.borrow_mut() = items.collect::<Result<_, _>>()?;
        Ok(())
    }
}

/// Runs a function of a library.
pub fn run(library: &str, symbol: &str, signature: &str, args: &[Value], base_dir: &Path) -> Result<Value, String> {
    let (types, gives) =
        read_signature(signature).ok_or_else(|| format!("La declaración de '{}' no es válida", symbol))?;
    if types.len() != args.len() {
        return Err(format!("La función de C '{}' lleva {} argumento(s), no {}", symbol, types.len(), args.len()));
    }
    if types.len() > MAX_ARGS {
        return Err(format!("Una función de C puede llevar hasta {} argumentos", MAX_ARGS));
    }
    let address = find(library, symbol, base_dir)?;
    let mut packed = Packed::default();
    // Both live until the function ends.
    let mut texts: Vec<CString> = Vec::new();
    let mut buffers: Vec<Lent> = Vec::new();
    for (i, (kind, v)) in types.iter().zip(args).enumerate() {
        let wrong = |why: String| format!("Argumento {} de la función de C '{}': {}", i + 1, symbol, why);
        let expected = |what: &str| wrong(format!("espera {}, no '{}'", what, v.type_name()));
        let bits = match (kind, v) {
            (CType::Num(n), _) => n.bits(v).map_err(wrong)?,
            (CType::Bool, Value::Bool(b)) => u64::from(*b),
            (CType::Bool, _) => return Err(expected("'bool'")),
            (CType::Text { optional: true } | CType::Pointer, Value::Void) => 0,
            (CType::Text { .. }, Value::Text(s)) => {
                let s = CString::new(s.as_str())
                    .map_err(|_| wrong("el texto tiene un '\\0', donde C lo daría por terminado".into()))?;
                texts.push(s);
                texts.last().expect("just added").as_ptr() as u64
            }
            (CType::Text { .. }, _) => return Err(expected("'text'")),
            (CType::Pointer, Value::Remote(r)) => match &**r {
                Remote::Pointer { address } => *address as u64,
                _ => return Err(expected("un puntero")),
            },
            (CType::Pointer, _) => return Err(expected("un puntero que haya dado otra función de C, o nulo")),
            (CType::Buffer(n), Value::List(_) | Value::Bytes(_)) => {
                if buffers.iter().any(|b| b.origin.is(v)) {
                    return Err(wrong("la misma lista ya va en otro argumento".into()));
                }
                let origin = match v {
                    Value::List(l) => Origin::List(Rc::clone(l)),
                    Value::Bytes(b) if n.size() == 1 => Origin::Bytes(Rc::clone(b)),
                    _ => return Err(expected("una lista de números")),
                };
                let mut lent = Lent::new(origin, *n).map_err(wrong)?;
                let place = lent.memory.as_mut_ptr() as u64;
                buffers.push(lent);
                place
            }
            (CType::Buffer(_), _) => return Err(expected("una lista de números")),
            (CType::Void, _) => unreachable!("not in a signature"),
        };
        packed.all.push((bits, kind.is_float()));
        if kind.is_float() {
            packed.floats.push(bits);
        } else {
            packed.whole.push(bits);
        }
    }
    let result = watch::during(library, symbol, || {
        // SAFETY: the program says that the function is like this. That cannot be checked, and
        // the manual says so. The memory of the arguments lives until the end.
        unsafe { call(address, &packed, gives.is_float()) }
    })?;
    let value = match gives {
        CType::Void => Value::Void,
        CType::Num(n) => n.value(result)?,
        // Only the low byte belongs to a `bool`.
        CType::Bool => Value::Bool(result as u8 != 0),
        CType::Text { optional } if result == 0 => {
            if !optional {
                return Err(format!("La función de C '{}' no dio un texto (NULL). Si puede pasar, declárala con '-> text?'", symbol));
            }
            Value::Void
        }
        // SAFETY: the declaration says that it is a text that ends in zero.
        CType::Text { .. } => Value::text(
            unsafe { CStr::from_ptr(result as *const c_char) }.to_string_lossy().into_owned(),
        ),
        CType::Pointer if result == 0 => Value::Void,
        CType::Pointer => Value::Remote(Arc::new(Remote::Pointer { address: result as usize })),
        CType::Buffer(_) => unreachable!("not in a signature"),
    };
    for lent in buffers {
        lent.give_back()?;
    }
    Ok(value)
}

/// The text in the bytes that C wrote in a list, up to the zero that ends it.
pub fn text_of(bytes: &[Value]) -> Result<Value, String> {
    let bytes = bytes
        .iter()
        .take_while(|v| !matches!(v, Value::Int(0)))
        .map(|v| match v {
            // A `char` has a sign in some systems.
            Value::Int(n) if (-128..256).contains(n) => Ok(*n as u8),
            _ => Err("externo.texto() lleva una lista de bytes: enteros entre 0 y 255"),
        })
        .collect::<Result<Vec<u8>, _>>()?;
    text_until_zero(&bytes)
}

pub fn text_until_zero(bytes: &[u8]) -> Result<Value, String> {
    let text = bytes.split(|b| *b == 0).next().unwrap_or_default();
    std::str::from_utf8(text)
        .map(Value::text)
        .map_err(|_| "Los bytes no son un texto UTF-8".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(symbol: &str, signature: &str, args: &[Value]) -> Result<Value, String> {
        run("libc", symbol, signature, args, Path::new("."))
    }

    #[test]
    fn calls_the_library_of_c() {
        let m = |symbol: &str, x: f64, y: f64| match run(
            "libm",
            symbol,
            "float,float->float",
            &[Value::Float(x), Value::Float(y)],
            Path::new("."),
        ) {
            Ok(Value::Float(n)) => n,
            other => panic!("{other:?}"),
        };
        assert_eq!(m("pow", 2.0, 10.0), 1024.0);
        assert_eq!(m("fmod", 7.5, 2.0), 1.5);
        assert!(matches!(c("abs", "int->int", &[Value::Int(-7)]), Ok(Value::Int(7))));
        assert!(matches!(c("strlen", "text->uint64", &[Value::text("ñandú")]), Ok(Value::Int(7))));
        assert!(matches!(c("getenv", "text->text?", &[Value::text("NO_HAY_NADA_ASÍ")]), Ok(Value::Void)));
        let half = run("libm", "ldexp", "float,int->float", &[Value::Int(1), Value::Int(-1)], Path::new("."));
        assert!(matches!(half, Ok(Value::Float(n)) if n == 0.5), "{half:?}");
    }

    #[test]
    fn c_writes_in_lists_and_returns_its_own_pointers() {
        let list = Value::list(vec![Value::Int(0); 4]);
        let copied = c("memset", "[uint8],int,uint64->puntero", &[list.clone(), Value::Int(65), Value::Int(3)]);
        assert!(matches!(copied, Ok(Value::Remote(_))));
        assert_eq!(list.to_string(), "[65, 65, 65, 0]");
        let Value::List(items) = &list else { unreachable!() };
        assert_eq!(text_of(&items.borrow()).unwrap().to_string(), "AAA");
        let memory = c("calloc", "uint64,uint64->puntero", &[Value::Int(4), Value::Int(4)]).unwrap();
        assert!(matches!(c("free", "puntero->void", &[memory]), Ok(Value::Void)));
        assert!(c("free", "puntero->void", &[Value::Int(1234)]).unwrap_err().contains("otra función de C"));
    }

    #[test]
    fn wrong_arguments_never_reach_the_library() {
        let why = |signature: &str, v: Value| c("abs", signature, &[v]).unwrap_err();
        assert!(why("int->int", Value::Int(1 << 40)).contains("no cabe"));
        assert!(why("int->int", Value::text("a")).contains("espera 'int'"));
        assert!(why("uint8->int", Value::Int(-1)).contains("no cabe"));
        assert!(why("text->int", Value::text("a\0b")).contains("\\0"));
        assert!(why("int,int->int", Value::Int(1)).contains("lleva 2"));
        assert!(why("cosa->int", Value::Int(1)).contains("no es válida"));
        assert!(why("[uint8]->int", Value::list(vec![Value::Int(1), Value::Int(300)])).contains("elemento 1"));
        assert!(c("no_existe_nada", "->int", &[]).unwrap_err().contains("no tiene la función"));
        assert!(run("no_hay_tal", "x", "->int", &[], Path::new(".")).unwrap_err().contains("No se encontró"));
    }
}
