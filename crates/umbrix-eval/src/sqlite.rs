//! SQLite through the copy that ships with the operating system: Windows 10 and later
//! include `winsqlite3.dll`, macOS its own library, and Linux almost always has one.
//! It is loaded when first used, so nothing has to be compiled or installed.

use crate::{limits, permissions};
use crate::value::Value;
use crate::value_map::ValueMap;
use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::rc::Rc;
use std::sync::OnceLock;

const OK: c_int = 0;
const ROW: c_int = 100;
const DONE: c_int = 101;
const OPEN_READONLY: c_int = 0x1;
const OPEN_READWRITE_CREATE: c_int = 0x2 | 0x4;
const BUSY_TIMEOUT_MS: c_int = 5000;

type Handle = *mut c_void;

/// `(datos, acción, detalle, detalle, base, vista)`: decides whether a query may do something.
type Authorizer = unsafe extern "system" fn(
    *mut c_void,
    c_int,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
) -> c_int;

/// Declares the functions taken from the library and how to look them up.
macro_rules! api {
    ($($name:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($name: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Api {
            /// SAFETY: `find` must return addresses of the real SQLite functions.
            #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
            unsafe fn load(find: impl Fn(&CStr) -> *mut c_void) -> Option<Self> {
                Some(Self {
                    $($name: {
                        let address = find($symbol);
                        if address.is_null() {
                            return None;
                        }
                        std::mem::transmute::<
                            *mut c_void,
                            unsafe extern "system" fn($($arg),*) $(-> $ret)?,
                        >(address)
                    },)*
                })
            }
        }
    };
}

api! {
    open = c"sqlite3_open_v2": fn(*const c_char, *mut Handle, c_int, *const c_char) -> c_int;
    close = c"sqlite3_close": fn(Handle) -> c_int;
    busy_timeout = c"sqlite3_busy_timeout": fn(Handle, c_int) -> c_int;
    errmsg = c"sqlite3_errmsg": fn(Handle) -> *const c_char;
    total_changes = c"sqlite3_total_changes": fn(Handle) -> c_int;
    prepare = c"sqlite3_prepare_v2": fn(Handle, *const c_char, c_int, *mut Handle, *mut *const c_char) -> c_int;
    step = c"sqlite3_step": fn(Handle) -> c_int;
    finalize = c"sqlite3_finalize": fn(Handle) -> c_int;
    parameter_count = c"sqlite3_bind_parameter_count": fn(Handle) -> c_int;
    bind_int = c"sqlite3_bind_int64": fn(Handle, c_int, i64) -> c_int;
    bind_double = c"sqlite3_bind_double": fn(Handle, c_int, f64) -> c_int;
    bind_null = c"sqlite3_bind_null": fn(Handle, c_int) -> c_int;
    bind_text = c"sqlite3_bind_text": fn(Handle, c_int, *const c_char, c_int, isize) -> c_int;
    column_count = c"sqlite3_column_count": fn(Handle) -> c_int;
    column_name = c"sqlite3_column_name": fn(Handle, c_int) -> *const c_char;
    column_type = c"sqlite3_column_type": fn(Handle, c_int) -> c_int;
    column_int = c"sqlite3_column_int64": fn(Handle, c_int) -> i64;
    column_double = c"sqlite3_column_double": fn(Handle, c_int) -> f64;
    column_bytes = c"sqlite3_column_bytes": fn(Handle, c_int) -> c_int;
    column_blob = c"sqlite3_column_blob": fn(Handle, c_int) -> *const u8;
    set_authorizer = c"sqlite3_set_authorizer": fn(Handle, Authorizer, *mut c_void) -> c_int;
}

fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(system::load)
        .as_ref()
        .ok_or_else(|| "No se encontró la biblioteca SQLite en este sistema".to_string())
}

#[cfg(unix)]
mod system {
    use super::*;

    extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_NOW: c_int = 2;

    pub fn load() -> Option<Api> {
        [
            c"libsqlite3.so.0",
            c"libsqlite3.so",
            c"/usr/lib/libsqlite3.dylib",
        ]
        .iter()
        .find_map(|name| {
            // SAFETY: both names are valid C strings and the library stays loaded for the
            // rest of the process, so the addresses never dangle.
            unsafe {
                let library = dlopen(name.as_ptr(), RTLD_NOW);
                if library.is_null() {
                    return None;
                }
                Api::load(|symbol| dlsym(library, symbol.as_ptr()))
            }
        })
    }
}

#[cfg(windows)]
mod system {
    use super::*;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExA(name: *const c_char, reserved: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// Only looks in the system folder, never next to the program or the user's files.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;

    pub fn load() -> Option<Api> {
        // SAFETY: as in the Unix version.
        unsafe {
            let library = LoadLibraryExA(
                c"winsqlite3.dll".as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if library.is_null() {
                return None;
            }
            Api::load(|symbol| GetProcAddress(library, symbol.as_ptr()))
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod system {
    pub fn load() -> Option<super::Api> {
        None
    }
}

struct Connection {
    api: &'static Api,
    db: Handle,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: `db` came from sqlite3_open_v2 and is closed only here.
        unsafe { (self.api.close)(self.db) };
    }
}

struct Statement<'a> {
    conn: &'a Connection,
    stmt: Handle,
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        // SAFETY: `stmt` came from sqlite3_prepare_v2 and is finalized only here.
        unsafe { (self.conn.api.finalize)(self.stmt) };
    }
}

// SAFETY (whole block): handles are valid while their wrappers live, every pointer passed
// outlives the call (texts are copied by SQLite, see TRANSIENT) and lengths match.
impl Connection {
    fn open(path: &str) -> Result<Self, String> {
        let api = api()?;
        let mut flags = OPEN_READWRITE_CREATE;
        let mut real = path.to_string();
        // In a confined program, the file that was looked at and no other: SQLite could read
        // the name in its own way.
        if let Some((file, only_read)) = permissions::database(path)? {
            real = file.to_str().ok_or("Ruta de base de datos inválida")?.to_string();
            if cfg!(windows) && !real.starts_with(r"\\?\UNC") {
                real = real.trim_start_matches(r"\\?\").to_string();
            }
            if only_read {
                flags = OPEN_READONLY;
            }
        }
        let c_path = CString::new(real).map_err(|_| "Ruta de base de datos inválida")?;
        let mut db = ptr::null_mut();
        let code = unsafe {
            (api.open)(
                c_path.as_ptr(),
                &mut db,
                flags,
                ptr::null(),
            )
        };
        // SQLite returns a handle even on failure, to be able to ask for the message.
        let conn = Self { api, db };
        if code != OK {
            return Err(format!("No se pudo abrir '{}': {}", path, conn.message()));
        }
        unsafe { (api.busy_timeout)(db, BUSY_TIMEOUT_MS) };
        if let Some(bytes) = limits::memory_limit() {
            // SQLite asks for its memory by itself. The oldest copies ignore this.
            conn.run(&format!("PRAGMA hard_heap_limit={bytes}"), &[])?;
        }
        if permissions::active().is_some() {
            let code = unsafe { (api.set_authorizer)(db, authorize, ptr::null_mut()) };
            if code != OK {
                return Err("Esta copia de SQLite no permite aislar un programa".into());
            }
        }
        Ok(conn)
    }

    fn message(&self) -> String {
        if let Some(refusal) = permissions::take_refusal() {
            return refusal;
        }
        if self.db.is_null() {
            return "memoria insuficiente".into();
        }
        unsafe { CStr::from_ptr((self.api.errmsg)(self.db)) }
            .to_string_lossy()
            .into_owned()
    }

    /// Runs every statement in `sql` and returns the rows of the last one.
    fn run(&self, sql: &str, params: &[Value]) -> Result<Vec<Value>, String> {
        let mut rest = sql;
        let mut rows = Vec::new();
        let mut used = false;
        loop {
            let len = c_int::try_from(rest.len()).map_err(|_| "Consulta demasiado larga")?;
            let mut stmt = ptr::null_mut();
            let mut tail = ptr::null();
            let start: *const c_char = rest.as_ptr().cast();
            let code = unsafe { (self.api.prepare)(self.db, start, len, &mut stmt, &mut tail) };
            if code != OK {
                return Err(self.message());
            }
            let consumed = (tail as usize).saturating_sub(start as usize);
            rest = rest.get(consumed..).unwrap_or("");
            // Only spaces or comments were left.
            if stmt.is_null() {
                break;
            }
            let stmt = Statement { conn: self, stmt };
            let expected = unsafe { (self.api.parameter_count)(stmt.stmt) } as usize;
            if expected > 0 || !params.is_empty() {
                if used {
                    return Err("Con parámetros solo se admite una sentencia por llamada".into());
                }
                if expected != params.len() {
                    return Err(format!(
                        "La consulta tiene {} parámetro(s) '?', pero se dieron {}",
                        expected,
                        params.len()
                    ));
                }
            }
            used = true;
            stmt.bind(params)?;
            rows = stmt.rows()?;
            if rest.trim().is_empty() {
                break;
            }
        }
        Ok(rows)
    }
}

/// What the queries of a confined program may do. SQLite asks before running each one.
///
/// SAFETY: SQLite calls it with null or valid C strings, and it never unwinds.
unsafe extern "system" fn authorize(
    _: *mut c_void,
    action: c_int,
    first: *const c_char,
    second: *const c_char,
    _: *const c_char,
    _: *const c_char,
) -> c_int {
    const PRAGMA: c_int = 19;
    const READ: c_int = 20;
    const ATTACH: c_int = 24;
    const CREATE_VTABLE: c_int = 29;
    const FUNCTION: c_int = 31;
    const DENY: c_int = 1;
    let text = |p: *const c_char| {
        (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().to_lowercase())
    };
    // Their names, in the copies of SQLite that include them.
    const ON_FILES: [&str; 9] = [
        "load_extension", "readfile", "writefile", "edit", "fsdir", "lsmode", "zipfile", "sqlite_dbpage", "csv",
    ];
    const TABLES: [&str; 8] = ["fts3", "fts4", "fts5", "fts5vocab", "fts4aux", "rtree", "rtree_i32", "geopoly"];
    let refused = |name: Option<String>| {
        Err(format!("Este programa está aislado y no puede usar '{}' en una consulta", name.unwrap_or_default()))
    };
    let decision = match action {
        // Also `VACUUM INTO`, which attaches the copy.
        ATTACH => {
            let path = (!first.is_null()).then(|| unsafe { CStr::from_ptr(first) }.to_str().ok());
            permissions::attach(path.flatten())
        }
        FUNCTION if text(second).is_some_and(|f| ON_FILES.contains(&f.as_str())) => refused(text(second)),
        READ if text(first).is_some_and(|t| ON_FILES.contains(&t.as_str())) => refused(text(first)),
        CREATE_VTABLE if !text(second).is_some_and(|m| TABLES.contains(&m.as_str())) => refused(text(second)),
        PRAGMA if text(first).is_some_and(|p| {
            matches!(p.as_str(), "temp_store_directory" | "data_store_directory" | "writable_schema")
        }) => refused(text(first)),
        _ => Ok(()),
    };
    match decision {
        Ok(()) => OK,
        Err(why) => {
            permissions::note_refusal(why);
            DENY
        }
    }
}

/// Tells SQLite to keep its own copy of the text.
const TRANSIENT: isize = -1;

impl Statement<'_> {
    fn bind(&self, params: &[Value]) -> Result<(), String> {
        let api = self.conn.api;
        for (i, value) in params.iter().enumerate() {
            let at = i as c_int + 1;
            let code = unsafe {
                match value {
                    Value::Void => (api.bind_null)(self.stmt, at),
                    Value::Int(v) => (api.bind_int)(self.stmt, at, *v),
                    Value::Bool(v) => (api.bind_int)(self.stmt, at, i64::from(*v)),
                    Value::Float(v) => (api.bind_double)(self.stmt, at, *v),
                    Value::Text(_) | Value::Variant(_) => {
                        let s = value.to_string();
                        let len = c_int::try_from(s.len()).map_err(|_| "Texto demasiado largo")?;
                        (api.bind_text)(self.stmt, at, s.as_ptr().cast(), len, TRANSIENT)
                    }
                    other => {
                        return Err(format!(
                            "El parámetro {} es '{}'; guarda listas y mapas con json.stringify()",
                            at,
                            other.type_name()
                        ))
                    }
                }
            };
            if code != OK {
                return Err(self.conn.message());
            }
        }
        Ok(())
    }

    fn rows(&self) -> Result<Vec<Value>, String> {
        let api = self.conn.api;
        let columns = unsafe { (api.column_count)(self.stmt) };
        let names: Vec<String> = (0..columns)
            .map(|c| {
                unsafe { CStr::from_ptr((api.column_name)(self.stmt, c)) }
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        let mut rows = Vec::new();
        loop {
            match unsafe { (api.step)(self.stmt) } {
                ROW => {
                    let row: ValueMap = names
                        .iter()
                        .zip(0..)
                        .map(|(name, c)| (name.clone(), self.column(c)))
                        .collect();
                    rows.push(Value::Map(Rc::new(RefCell::new(row))));
                }
                DONE => return Ok(rows),
                _ => return Err(self.conn.message()),
            }
        }
    }

    fn column(&self, c: c_int) -> Value {
        let api = self.conn.api;
        unsafe {
            match (api.column_type)(self.stmt, c) {
                1 => Value::Int((api.column_int)(self.stmt, c)),
                2 => Value::Float((api.column_double)(self.stmt, c)),
                kind @ (3 | 4) => {
                    // The pointer must be requested before the length.
                    let data = (api.column_blob)(self.stmt, c);
                    let len = (api.column_bytes)(self.stmt, c) as usize;
                    let bytes = if data.is_null() {
                        &[][..]
                    } else {
                        std::slice::from_raw_parts(data, len)
                    };
                    if kind == 3 {
                        Value::text(String::from_utf8_lossy(bytes).into_owned())
                    } else {
                        let items = bytes.iter().map(|b| Value::Int(i64::from(*b))).collect();
                        Value::List(Rc::new(RefCell::new(items)))
                    }
                }
                _ => Value::Void,
            }
        }
    }
}

/// A connection kept open while its transaction lasts.
struct Transaction {
    file: PathBuf,
    conn: Rc<Connection>,
    /// 1 for the transaction itself; more inside others on the same file.
    depth: usize,
}

thread_local! {
    /// Transactions under way in this thread. A background task has its own connection, so
    /// it waits for the others to finish instead of mixing with them.
    static OPEN: RefCell<Vec<Transaction>> = const { RefCell::new(Vec::new()) };
}

/// The same file always gives the same path, however it was written.
fn real_path(path: &str) -> PathBuf {
    let given = Path::new(path);
    let Some(name) = given.file_name().filter(|_| path != ":memory:") else {
        return given.to_path_buf();
    };
    // The file may not exist yet, but its folder must.
    let folder = match given.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    given
        .canonicalize()
        .or_else(|_| folder.canonicalize().map(|f| f.join(name)))
        .unwrap_or_else(|_| given.to_path_buf())
}

/// The connection of the transaction under way on that file, or a new one.
fn connect(path: &str) -> Result<Rc<Connection>, String> {
    let running = OPEN.with_borrow(|open| {
        // Most programs call this without any transaction: do not touch the disk.
        let file = (!open.is_empty()).then(|| real_path(path))?;
        open.iter().find(|t| t.file == file).map(|t| Rc::clone(&t.conn))
    });
    match running {
        Some(conn) => Ok(conn),
        None => Connection::open(path).map(Rc::new),
    }
}

/// Runs one or several statements and returns how many rows they changed.
pub fn exec(path: &str, sql: &str, params: &[Value]) -> Result<i64, String> {
    let conn = connect(path)?;
    let changes = || i64::from(unsafe { (conn.api.total_changes)(conn.db) });
    let before = changes();
    conn.run(sql, params)?;
    Ok(changes() - before)
}

pub fn query(path: &str, sql: &str, params: &[Value]) -> Result<Vec<Value>, String> {
    connect(path)?.run(sql, params)
}

/// Runs `body` so that everything it does on that file is saved together, or not at all if
/// it fails. One inside another only undoes its own part.
pub fn transaction<T, E>(
    path: &str,
    body: impl FnOnce() -> Result<T, E>,
    to_error: impl Fn(String) -> E,
) -> Result<T, E> {
    let file = real_path(path);
    let outer = OPEN.with_borrow_mut(|open| {
        let t = open.iter_mut().find(|t| t.file == file)?;
        t.depth += 1;
        Some((Rc::clone(&t.conn), t.depth))
    });
    let (conn, depth) = match outer {
        Some(found) => found,
        None => {
            let turn = permissions::files_turn();
            let conn = Rc::new(Connection::open(path).map_err(&to_error)?);
            drop(turn);
            OPEN.with_borrow_mut(|open| {
                open.push(Transaction {
                    file: file.clone(),
                    conn: Rc::clone(&conn),
                    depth: 1,
                })
            });
            (conn, 1)
        }
    };
    let result = run_transaction(&conn, depth, body, to_error);
    OPEN.with_borrow_mut(|open| {
        if depth == 1 {
            open.retain(|t| t.file != file);
        } else if let Some(t) = open.iter_mut().find(|t| t.file == file) {
            t.depth = depth - 1;
        }
    });
    result
}

fn run_transaction<T, E>(
    conn: &Connection,
    depth: usize,
    body: impl FnOnce() -> Result<T, E>,
    to_error: impl Fn(String) -> E,
) -> Result<T, E> {
    let (begin, commit, undo) = if depth == 1 {
        // Asking to write from the start waits for its turn; asking later could fail.
        ("BEGIN IMMEDIATE".into(), "COMMIT".into(), "ROLLBACK".into())
    } else {
        (
            format!("SAVEPOINT umbrix_{depth}"),
            format!("RELEASE umbrix_{depth}"),
            format!("ROLLBACK TO umbrix_{depth}; RELEASE umbrix_{depth}"),
        )
    };
    let run = |sql: &str| conn.run(sql, &[]).map_err(&to_error);
    run(&begin)?;
    let done = body().and_then(|value| run(&commit).map(|_| value));
    if done.is_err() {
        // SQLite may have undone it already, for example with the disk full.
        let _ = conn.run(&undo, &[]);
    }
    done
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    #[test]
    fn stores_and_returns_every_type() {
        let path = std::env::temp_dir().join(format!("umbrix_sqlite_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = path.to_str().unwrap();
        let odd = Value::Text("O'Brien \"Ñandú\" 🚀\0fin".into());
        exec(db, "CREATE TABLE t (a, b, c, d); -- fin\n", &[]).unwrap();
        let params = [odd.clone(), Value::Int(i64::MIN), Value::Float(2.5), Value::Void];
        assert_eq!(exec(db, "INSERT INTO t VALUES (?, ?, ?, ?)", &params), Ok(1));
        let rows = query(db, "SELECT a, b, c, d, x'00ff' AS e FROM t WHERE a = ?", &[odd]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].to_string(),
            "{ a: O'Brien \"Ñandú\" 🚀\0fin, b: -9223372036854775808, c: 2.5, d: nulo, e: [0, 255] }"
        );
        assert!(query(db, "SELECT * FROM nada", &[]).unwrap_err().contains("nada"));
        assert!(query(db, "SELECT ?", &[]).unwrap_err().contains("parámetro"));
        assert!(exec(db, "SELECT 1; SELECT ?", &[Value::Int(1)]).is_err());
        assert!(query("/no/existe/x.db", "SELECT 1", &[]).is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn transactions_are_saved_whole_or_not_at_all() {
        let path = std::env::temp_dir().join(format!("umbrix_trans_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = path.to_str().unwrap();
        // The same file under another name.
        let odd = path.parent().unwrap().join(".").join(path.file_name().unwrap());
        let odd = odd.to_str().unwrap();
        let count = || query(db, "SELECT count(*) AS n FROM t", &[]).unwrap()[0].to_string();
        let add = |db: &str| exec(db, "INSERT INTO t VALUES (1)", &[]);
        let text = |e: String| e;
        exec(db, "CREATE TABLE t (a)", &[]).unwrap();
        assert_eq!(transaction(db, || add(db).and(add(odd)), text), Ok(1));
        assert_eq!(count(), "{ n: 2 }");
        let failed = transaction(db, || add(db).and(Err::<(), _>("no".to_string())), text);
        assert_eq!(failed, Err("no".into()));
        assert_eq!(count(), "{ n: 2 }");
        let nested = transaction(
            db,
            || {
                add(db)?;
                let _ = transaction(odd, || add(db).and(Err::<(), _>(String::new())), text);
                transaction(db, || add(db), text)
            },
            text,
        );
        assert_eq!(nested, Ok(1));
        assert_eq!(count(), "{ n: 4 }");
        assert!(OPEN.with_borrow(|o| o.is_empty()));
        assert!(transaction("/no/existe/x.db", || Ok(()), text).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
