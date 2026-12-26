//! What a confined program may touch outside itself: `umbrix run --aislado`.
//!
//! Everything that reaches the outside passes through here: `check` sees each call to a
//! native before it runs, and the few places that act later (redirects, files streamed by the
//! server, databases attached by a query) ask again with the functions below. The permissions
//! are set once for the whole process, before the program starts, so nothing in it can change
//! them, not even from another thread.

use crate::value::Value;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, OnceLock};
use umbrix_ast::{Diagnostic, DiagnosticKind, Span};

/// What a native needs, with the position of the argument that says which one.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Need {
    Read(usize),
    Write(usize),
    /// The entry of a folder itself, not what a link leads to.
    Remove(usize),
    /// `fs.rename`
    Move,
    /// A SQLite file.
    Database,
    Connect(usize),
    Serve,
    Run,
    /// Starts Python or Node, by the name of the language.
    Language(usize),
    /// Loads a library of C, which can do whatever a program can.
    CLibrary(usize),
    Env,
    /// Windows and notifications.
    Window,
    Launch,
}

const NOTHING: Option<&[Need]> = Some(&[]);

/// The needs of every native, or nothing for the ones that nobody classified: those are
/// refused, and a test fails. A native that touches neither files, network, programs nor the
/// system goes in the first group.
fn needs(name: &str) -> Option<&'static [Need]> {
    use Need::*;
    match name {
        "say" | "print" | "input" | "len" | "text" | "int" | "float" | "type_of" | "push"
        | "pop" | "map" | "filter" | "sum" | "upper" | "lower" | "reverse" | "trim" | "split"
        | "join" | "replace" | "contains" | "starts_with" | "ends_with" | "sort" | "sort_by"
        | "keys" | "values" | "remove" | "slice" | "index_of" | "fail" | "attempt" | "wait"
        | "range" | "format" | "reduce" | "char_code" | "from_code" => NOTHING,
        "math.pi" | "math.e" | "math.sqrt" | "math.pow" | "math.abs" | "math.floor"
        | "math.ceil" | "math.trunc" | "math.round" | "math.sin" | "math.cos" | "math.tan"
        | "math.log" | "math.log10" | "math.exp" | "math.min" | "math.max" | "math.random"
        | "math.random_int" | "math.asin" | "math.acos" | "math.atan" | "math.atan2"
        | "math.sinh" | "math.cosh" | "math.tanh" => NOTHING,
        // Only the text of the path.
        "path.join" | "path.name" | "path.ext" | "path.parent" => NOTHING,
        "json.stringify" | "json.parse" | "csv.parse" => NOTHING,
        "time.now" | "time.sleep" | "time.today" | "time.iso" | "time.clock" | "time.format"
        | "time.parse" | "time.parts" | "time.make" => NOTHING,
        "crypto.sha256" | "crypto.b64_encode" | "crypto.b64_decode" | "crypto.uuid"
        | "crypto.random_hex" | "crypto.hash_password" | "crypto.verify_password" => NOTHING,
        "regex.is_match" | "regex.find_all" | "regex.replace" | "regex.search"
        | "regex.matches" | "regex.split" => NOTHING,
        "web.html" | "web.json" | "web.text" | "web.status" | "web.sse" | "web.escape"
        | "web.form" => NOTHING,
        // On a connection that the server already has.
        "web.send" | "web.close" => NOTHING,
        "os.args" | "os.cwd" | "os.name" | "os.exit" => NOTHING,
        "canal.crear" | "canal.enviar" | "canal.recibir" | "canal.cerrar" | "canal.turno" => {
            NOTHING
        }
        // The files inside Umbrix itself.
        "umbrix.recurso" | "umbrix.recursos" | "umbrix.nativas" | "umbrix.firma" | "umbrix.llamar" | "umbrix.identidad" => NOTHING,
        "bits.y" | "bits.o" | "bits.xor" | "bits.no" | "bits.izquierda" | "bits.derecha" => {
            NOTHING
        }
        // They only work with what they receive.
        "bytes.nuevo" | "bytes.de_lista" | "bytes.a_lista" | "bytes.de_texto"
        | "bytes.a_texto" | "bytes.codificacion" | "bytes.unir" | "bytes.agregar"
        | "bytes.agregar_entero" | "bytes.agregar_decimal" | "bytes.entero"
        | "bytes.decimal" | "bytes.poner" | "bytes.poner_entero" | "bytes.buscar"
        | "bytes.hex" | "bytes.de_hex" | "bytes.base64" | "bytes.de_base64"
        | "bytes.base32" | "bytes.de_base32" | "bytes.crc32" | "bytes.adler32"
        | "bytes.sha256" | "bytes.comprimir" | "bytes.descomprimir" | "xml.trocear"
        | "imagen.info" | "imagen.decodificar" | "imagen.codificar"
        | "imagen.redimensionar" | "imagen.recortar" | "imagen.girar" | "imagen.rotar"
        | "imagen.color" | "imagen.filtro" | "imagen.desenfocar" | "imagen.poligono"
        | "imagen.pegar" | "imagen.canales" => NOTHING,
        // Only calculations. The limit of `tensor.memoria` cannot go over the one of `--memoria`.
        "tensor.crear" | "tensor.ceros" | "tensor.unos" | "tensor.lleno" | "tensor.rango"
        | "tensor.identidad" | "tensor.azar" | "tensor.normal" | "tensor.permutacion"
        | "tensor.uno_de" | "tensor.forma" | "tensor.tamano" | "tensor.precision" | "tensor.como"
        | "tensor.lista" | "tensor.enteros" | "tensor.valor" | "tensor.exp" | "tensor.log"
        | "tensor.raiz" | "tensor.abs" | "tensor.seno" | "tensor.coseno" | "tensor.tanh"
        | "tensor.sigmoide" | "tensor.relu" | "tensor.piso" | "tensor.redondear" | "tensor.signo"
        | "tensor.potencia" | "tensor.mayor" | "tensor.mayor_igual" | "tensor.menor"
        | "tensor.menor_igual" | "tensor.igual" | "tensor.distinto" | "tensor.recortar"
        | "tensor.elegir" | "tensor.suma" | "tensor.media" | "tensor.varianza" | "tensor.max"
        | "tensor.min" | "tensor.posicion_max" | "tensor.posicion_min" | "tensor.acumulada"
        | "tensor.orden" | "tensor.donde" | "tensor.softmax" | "tensor.log_softmax"
        | "tensor.reformar" | "tensor.transponer" | "tensor.unir" | "tensor.apilar"
        | "tensor.cortar" | "tensor.tomar" | "tensor.juntar" | "tensor.sumar_en"
        | "tensor.expandir" | "tensor.sumar_a" | "tensor.triangular" | "tensor.rellenar"
        | "tensor.producto" | "tensor.resolver" | "tensor.svd" | "tensor.convolucion"
        | "tensor.agrupar" | "tensor.ventanas" | "tensor.desde_ventanas" | "tensor.memoria"
        | "tensor.hilos" => NOTHING,
        // They draw on the page that `lienzo.abrir` opened.
        "lienzo.limpiar" | "lienzo.rectangulo" | "lienzo.circulo" | "lienzo.linea"
        | "lienzo.poligono" | "lienzo.texto" | "lienzo.imagen" | "lienzo.teclas"
        | "lienzo.raton" | "lienzo.animar" | "lienzo.detener" => NOTHING,

        "fs.read" | "fs.exists" | "fs.list" | "fs.walk" | "fs.stat" | "fs.read_bytes"
        | "crypto.sha256_file" | "web.file" | "tensor.cargar" | "bytes.leer" => Some(&[Read(0)]),
        "fs.write" | "fs.append" | "fs.replace" | "fs.mkdir" | "fs.write_bytes"
        | "tensor.guardar" | "bytes.escribir" => Some(&[Write(0)]),
        "fs.remove" | "fs.remove_dir" => Some(&[Remove(0)]),
        "fs.copy" => Some(&[Read(0), Write(1)]),
        "fs.rename" => Some(&[Move]),
        "sqlite.exec" | "sqlite.query" | "sqlite.transaction" => Some(&[Database]),
        "http.get" | "http.post" | "http.put" | "http.patch" | "http.delete" => {
            Some(&[Connect(0)])
        }
        "http.request" | "http.stream" => Some(&[Connect(1)]),
        "http.serve" | "web.serve" => Some(&[Serve]),
        "os.run" => Some(&[Run]),
        "__externo" | "externo.modulo" | "externo.codigo" => Some(&[Language(0)]),
        "__externo_c" => Some(&[CLibrary(0)]),
        // On objects that already exist, or only data.
        "externo.valor" | "externo.tupla" | "externo.conjunto"
        | "externo.fecha" | "externo.corte" | "externo.cerrar" | "externo.texto" => NOTHING,
        "os.env" => Some(&[Env]),
        "os.notify" | "lienzo.abrir" => Some(&[Window]),
        "os.launch_window" => Some(&[Launch]),
        _ => None,
    }
}

/// The ones of a kind that were allowed.
#[derive(Debug, Clone, PartialEq)]
enum Grant<T> {
    All,
    Only(Vec<T>),
}

impl<T> Default for Grant<T> {
    fn default() -> Self {
        Self::Only(Vec::new())
    }
}

impl<T> Grant<T> {
    fn add(&mut self, item: Option<T>) {
        match (item, self) {
            (Some(item), Self::Only(items)) => items.push(item),
            (Some(_), Self::All) => {}
            (None, all) => *all = Self::All,
        }
    }

    fn has(&self, fits: impl Fn(&T) -> bool) -> bool {
        match self {
            Self::All => true,
            Self::Only(items) => items.iter().any(fits),
        }
    }
}

/// `ejemplo.com`, `*.ejemplo.com`, `ejemplo.com:8080`.
#[derive(Debug, Clone, PartialEq)]
struct Host {
    name: String,
    port: Option<u16>,
}

impl Host {
    fn read(text: &str) -> Option<Self> {
        let (name, port) = split_port(text)?;
        let bare = name.strip_prefix("*.").unwrap_or(&name);
        is_host(bare).then_some(Self { name, port })
    }

    fn fits(&self, name: &str, port: u16) -> bool {
        let same = match self.name.strip_prefix('*') {
            // `*.a.com` is any name that ends in `.a.com`.
            Some(end) => name.len() > end.len() && name.ends_with(end),
            None => name == self.name,
        };
        same && self.port.is_none_or(|p| p == port)
    }
}

/// `a.com:80` or `[::1]:80`, with the name in lower case.
fn split_port(text: &str) -> Option<(String, Option<u16>)> {
    let end = match text.strip_prefix('[') {
        Some(rest) => rest.find(']')? + 2,
        None => text.find(':').unwrap_or(text.len()),
    };
    let (name, port) = text.split_at(end);
    let port = match port.strip_prefix(':') {
        None if port.is_empty() => None,
        None => return None,
        Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            Some(digits.parse().ok()?)
        }
        Some(_) => return None,
    };
    Some((name.to_ascii_lowercase(), port))
}

/// Only plain names and addresses: anything else could mean one host here and another one to
/// the program that connects.
fn is_host(name: &str) -> bool {
    if let Some(inside) = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        return inside.parse::<std::net::Ipv6Addr>().is_ok();
    }
    let is_label = |l: &str| {
        !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    !name.is_empty() && name.split('.').all(is_label)
}

/// Host and port of an address, if there is no doubt about them.
fn authority(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (name, port) = split_port(&rest[..end])?;
    is_host(&name).then_some((name, port.unwrap_or(default)))
}

/// `8080`, which is only for this computer, or `0.0.0.0:8080`.
#[derive(Debug, Clone, PartialEq)]
struct Door {
    address: Option<IpAddr>,
    port: u16,
}

impl Door {
    fn read(text: &str) -> Option<Self> {
        if let Ok(port) = text.parse() {
            return Some(Self { address: None, port });
        }
        let door: SocketAddr = text.parse().ok()?;
        Some(Self {
            address: Some(door.ip()),
            port: door.port(),
        })
    }

    fn fits(&self, door: SocketAddr) -> bool {
        let same = self.address.map_or(door.ip().is_loopback(), |a| a == door.ip());
        same && self.port == door.port()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Permissions {
    read: Grant<PathBuf>,
    write: Grant<PathBuf>,
    connect: Grant<Host>,
    serve: Grant<Door>,
    run: Grant<String>,
    env: Grant<String>,
    window: bool,
    /// Folder of the project, whose code cannot be changed from inside.
    project: Option<PathBuf>,
    source: Source,
}

/// Who gave the permissions, which is where to ask for more.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Source {
    #[default]
    Flags,
    /// The `[permisos]` table of its project.
    Project,
    /// They came inside an app.
    App,
}

/// The kinds of permissions, as they are written.
pub const KINDS: [&str; 7] = ["leer", "escribir", "red", "servir", "ejecutar", "entorno", "ventana"];

impl Permissions {
    /// Adds one, such as `leer` with `datos`. Without a value it allows all of that kind.
    /// Relative paths start at `base`.
    pub fn allow(&mut self, kind: &str, value: Option<&str>, base: &Path) -> Result<(), String> {
        let wrong = |what: &str| Err(format!("'{}:{}' no sirve: {}", kind, value.unwrap_or(""), what));
        if value.is_some_and(|v| v.trim().is_empty()) {
            return wrong("falta decir cuál");
        }
        match kind {
            "leer" | "escribir" => {
                let path = match value.map(|v| real_path(&base.join(v))) {
                    None => None,
                    Some(Ok(path)) => Some(path),
                    Some(Err(e)) => return wrong(&e.to_string()),
                };
                let grant = if kind == "leer" { &mut self.read } else { &mut self.write };
                grant.add(path);
            }
            "red" => match value.map(Host::read) {
                Some(None) => return wrong("escribe el nombre del sitio, como api.ejemplo.com o localhost:3000"),
                host => self.connect.add(host.flatten()),
            },
            "servir" => match value.map(Door::read) {
                Some(None) => return wrong("escribe el número del puerto, como 8080, o 0.0.0.0:8080 para otros equipos"),
                door => self.serve.add(door.flatten()),
            },
            "ejecutar" => self.run.add(value.map(String::from)),
            "entorno" => self.env.add(value.map(String::from)),
            "ventana" if value.is_none() => self.window = true,
            "ventana" => return wrong("no lleva nada después"),
            other => {
                let close = umbrix_ast::natives::suggest(other, KINDS);
                let help = close.map_or(format!("Hay: {}", KINDS.join(", ")), |c| format!("¿Quisiste decir '{}'?", c));
                return Err(format!("No existe el permiso '{}'. {}", other, help));
            }
        }
        Ok(())
    }

    pub fn come_from(&mut self, source: Source) {
        self.source = source;
    }

    /// Its code and its `umbrix.toml` stay as they are: changing them would be a way to have
    /// more permissions the next time.
    pub fn protect(&mut self, project: &Path) {
        self.project = project.canonicalize().ok();
    }

    fn may_read(&self, path: &Path) -> bool {
        inside(&self.read, path)
    }

    fn may_write(&self, path: &Path) -> bool {
        inside(&self.write, path)
    }

    /// Code or settings of the project, by its name: the file may not exist yet.
    fn is_code(&self, path: &Path) -> bool {
        let Some(rest) = self.project.as_ref().and_then(|p| path.strip_prefix(p).ok()) else {
            return false;
        };
        let is_ours = |part: &OsStr| {
            // Windows ignores what goes after the name.
            let name = part.to_string_lossy().to_lowercase();
            let name = name.split(':').next().unwrap_or("").trim_end_matches([' ', '.']);
            name.ends_with(".urx") || matches!(name, "umbrix.toml" | "umbrix.lock" | ".git" | ".umbrix_modules")
        };
        rest.iter().any(is_ours)
    }
}

fn inside(grant: &Grant<PathBuf>, path: &Path) -> bool {
    // They tell the variables and the memory of the process: not even with everything allowed.
    let is_system = |p: &Path| ["/proc", "/sys", "/dev"].iter().any(|s| p.starts_with(s));
    match grant {
        Grant::All => !is_system(path),
        Grant::Only(roots) => roots
            .iter()
            .any(|root| path.starts_with(root) && (is_system(root) || !is_system(path))),
    }
}

/// Where a path really leads, following every link, even if the file does not exist yet.
fn real_path(path: &Path) -> io::Result<PathBuf> {
    let mut missing = Vec::new();
    let full = std::env::current_dir()?.join(path);
    let mut here = full.as_path();
    loop {
        match here.canonicalize() {
            Ok(mut real) => {
                real.extend(missing.iter().rev());
                return Ok(real);
            }
            // A link that leads nowhere: writing on it would make the file at the other end.
            Err(_) if here.symlink_metadata().is_ok() => {
                return Err(io::Error::other("no se puede saber a dónde lleva"));
            }
            Err(e) => {
                // `..` after a folder that does not exist has no name.
                let (Some(name), Some(parent)) = (here.file_name(), here.parent()) else {
                    return Err(e);
                };
                missing.push(name.to_os_string());
                here = parent;
            }
        }
    }
}

/// The entry itself, which may be a link, in its real folder.
fn real_entry(path: &Path) -> io::Result<PathBuf> {
    let last = path.components().next_back();
    match (last, path.parent()) {
        (Some(Component::Normal(name)), Some(folder)) => Ok(real_path(folder)?.join(name)),
        _ => real_path(path),
    }
}

/// Whether a folder has code inside, or too many things to know.
fn has_code(folder: &Path, left: &mut usize) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return folder.extension().is_some_and(|e| e.eq_ignore_ascii_case("urx"));
    };
    for entry in entries.flatten() {
        *left = left.saturating_sub(1);
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let is_folder = entry.file_type().is_ok_and(|t| t.is_dir());
        if *left == 0
            || name.ends_with(".urx")
            || matches!(name.as_str(), "umbrix.toml" | "umbrix.lock" | ".git")
            || (is_folder && has_code(&entry.path(), left))
        {
            return true;
        }
    }
    false
}

static ACTIVE: OnceLock<Permissions> = OnceLock::new();

/// Confines this process from now on. Only the first call counts.
pub fn confine(permissions: Permissions) -> bool {
    ACTIVE.set(permissions).is_ok()
}

pub fn active() -> Option<&'static Permissions> {
    ACTIVE.get()
}

/// Folders with the files of the requests being attended, which the program did not choose
/// and may read while they last.
static LENT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn lent() -> MutexGuard<'static, Vec<PathBuf>> {
    LENT.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn lend(folder: &Path) {
    if active().is_some() {
        lent().extend(folder.canonicalize().ok());
    }
}

/// Before the folder is removed.
pub fn take_back(folder: &Path) {
    if active().is_some() {
        let real = folder.canonicalize().ok();
        lent().retain(|f| Some(f) != real.as_ref());
    }
}

fn is_lent(path: &Path) -> bool {
    active().is_some() && lent().iter().any(|f| path != f && path.starts_with(f))
}

/// Something that was not allowed.
#[derive(Debug, Clone)]
pub struct Refusal {
    message: String,
    /// What would allow it, as in `leer:datos/a.txt`.
    flag: String,
}

impl Refusal {
    fn new(what: impl fmt::Display, flag: impl Into<String>) -> Self {
        Self {
            message: format!("Este programa está aislado y no puede {}", what),
            flag: flag.into(),
        }
    }

    fn hint(&self) -> String {
        if self.flag.is_empty() {
            return "Un programa aislado nunca puede hacerlo".into();
        }
        match active().map(|p| p.source).unwrap_or_default() {
            Source::Flags => format!("Si confías en que lo haga, ejecútalo con --permitir={}", self.flag),
            Source::Project => {
                let line = match self.flag.split_once(':') {
                    Some((kind, value)) => format!("{} = [\"{}\"]", kind, value),
                    None => format!("{} = true", self.flag),
                };
                format!("Si lo necesita, agrégalo a la tabla [permisos] de umbrix.toml: {}", line)
            }
            Source::App => format!("Quien hizo la app puede agregarlo al crearla: --permitir={}", self.flag),
        }
    }

    pub fn at(self, span: Span) -> Diagnostic {
        let hint = self.hint();
        Diagnostic::new(DiagnosticKind::RuntimeError, self.message, span).with_hint(hint)
    }
}

/// For the places whose errors are only a text.
impl From<Refusal> for String {
    fn from(refusal: Refusal) -> String {
        format!("{}. {}", refusal.message, refusal.hint())
    }
}

/// Between looking at where a path leads and using it nobody else in the program may move
/// what is there: every use of a file takes this turn.
static FILES: Mutex<()> = Mutex::new(());

pub type Turn = MutexGuard<'static, ()>;

/// The turn to use files, only needed in a confined program.
pub fn files_turn() -> Option<Turn> {
    active().map(|_| FILES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Looks at a call before it is made. The turn, if any, must be kept until it ends.
pub fn check(name: &str, args: &[Value], span: Span) -> Result<Option<Turn>, Diagnostic> {
    let Some(allowed) = active() else {
        return Ok(None);
    };
    let Some(needs) = needs(name) else {
        return Err(Refusal::new(format!("usar {}()", name), "").at(span));
    };
    // A transaction runs code of the program: it takes the turn by itself when needed.
    let uses_files = needs.iter().any(|n| {
        matches!(n, Need::Read(_) | Need::Write(_) | Need::Remove(_) | Need::Move | Need::Database)
    });
    let turn = if uses_files && name != "sqlite.transaction" { files_turn() } else { None };
    for need in needs {
        allowed.meets(*need, args).map_err(|r| r.at(span))?;
    }
    Ok(turn)
}

impl Permissions {
    fn meets(&self, need: Need, args: &[Value]) -> Result<(), Refusal> {
        // An argument of another type makes the native fail by itself, touching nothing.
        let text = |at: usize| match args.get(at) {
            Some(Value::Text(t)) => Some(t.to_string()),
            _ => None,
        };
        match need {
            Need::Read(at) => text(at).map_or(Ok(()), |p| self.read(Path::new(&p)).map(|_| ())),
            Need::Write(at) => text(at).map_or(Ok(()), |p| self.write(Path::new(&p)).map(|_| ())),
            Need::Remove(at) => text(at).map_or(Ok(()), |p| self.remove(Path::new(&p)).map(|_| ())),
            Need::Move => match (text(0), text(1)) {
                (Some(from), Some(to)) => self.rename(Path::new(&from), Path::new(&to)),
                _ => Ok(()),
            },
            Need::Database => text(0).map_or(Ok(()), |p| self.database(&p).map(|_| ())),
            Need::Connect(at) => text(at).map_or(Ok(()), |url| self.connect(&url)),
            // `may_serve` looks at it once its options, which say for whom it is, are known.
            Need::Serve => Ok(()),
            Need::Run => text(0).map_or(Ok(()), |program| self.run(&program)),
            Need::Language(at) => match text(at).and_then(|l| crate::Lang::named(&l)) {
                Some(lang) => self.language(&lang.programs()),
                None => Ok(()),
            },
            Need::CLibrary(at) => text(at).map_or(Ok(()), |name| {
                if self.run.has(|allowed| *allowed == name) { Ok(()) } else { self.run(&name) }
            }),
            Need::Env => text(0).map_or(Ok(()), |name| self.env(&name)),
            Need::Window => self.window(),
            Need::Launch => {
                self.window()?;
                text(0).map_or(Ok(()), |url| self.open_page(&url))
            }
        }
    }

    fn serve(&self, door: SocketAddr) -> Result<(), Refusal> {
        if self.serve.has(|d| d.fits(door)) {
            return Ok(());
        }
        if door.ip().is_loopback() {
            let what = format!("abrir un servidor en el puerto {}", door.port());
            return Err(Refusal::new(what, format!("servir:{}", door.port())));
        }
        let what = format!("abrir un servidor para otros equipos en {}", door);
        Err(Refusal::new(what, format!("servir:{}", door)))
    }

    fn read(&self, path: &Path) -> Result<PathBuf, Refusal> {
        let refusal = || Refusal::new(format!("leer '{}'", shown(path)), format!("leer:{}", shown(path)));
        let real = real_path(path).map_err(|_| refusal())?;
        if self.may_read(&real) || is_lent(&real) {
            Ok(real)
        } else {
            Err(refusal())
        }
    }

    fn write(&self, path: &Path) -> Result<PathBuf, Refusal> {
        self.change(path, real_path(path))
    }

    fn remove(&self, path: &Path) -> Result<PathBuf, Refusal> {
        // A received file may be moved to its place.
        if let Some(entry) = real_entry(path).ok().filter(|e| is_lent(e) && !e.is_dir()) {
            return Ok(entry);
        }
        let entry = self.change(path, real_entry(path))?;
        // Without its `umbrix.toml` a project has no limits.
        let has_project = self.project.as_ref().is_some_and(|p| p.starts_with(&entry));
        if has_project || (self.is_inside_project(&entry) && entry.is_dir() && has_code(&entry, &mut 20_000)) {
            return Err(self.code_refusal(path));
        }
        Ok(entry)
    }

    fn change(&self, path: &Path, real: io::Result<PathBuf>) -> Result<PathBuf, Refusal> {
        let refusal = || Refusal::new(format!("escribir en '{}'", shown(path)), format!("escribir:{}", shown(path)));
        let real = real.map_err(|_| refusal())?;
        if !self.may_write(&real) {
            return Err(refusal());
        }
        if self.is_code(&real) {
            return Err(self.code_refusal(path));
        }
        Ok(real)
    }

    fn code_refusal(&self, path: &Path) -> Refusal {
        Refusal::new(format!("cambiar '{}': es código o la configuración de su propio proyecto", shown(path)), "")
    }

    fn is_inside_project(&self, path: &Path) -> bool {
        self.project.as_ref().is_some_and(|p| path.starts_with(p))
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), Refusal> {
        let source = self.remove(from)?;
        let target = self.remove(to)?;
        // What nobody may read must not end where it can be read.
        if self.may_read(&target) && !self.may_read(&source) && !is_lent(&source) {
            return Err(Refusal::new(format!("leer '{}'", shown(from)), format!("leer:{}", shown(from))));
        }
        // Nor code arrive inside a folder that seems to have none.
        if self.is_inside_project(&target) && source.is_dir() && has_code(&source, &mut 20_000) {
            return Err(self.code_refusal(to));
        }
        Ok(())
    }

    /// The real path of a database, and whether it can only be read.
    fn database(&self, path: &str) -> Result<Option<(PathBuf, bool)>, Refusal> {
        if path.is_empty() || path == ":memory:" {
            return Ok(None);
        }
        // Reading comes with it: whoever writes a database can also ask it.
        let real = self.read(Path::new(path))?;
        if self.may_write(&real) && !self.is_code(&real) {
            return Ok(Some((real, false)));
        }
        if !real.exists() {
            self.write(Path::new(path))?;
        }
        Ok(Some((real, true)))
    }

    fn connect(&self, url: &str) -> Result<(), Refusal> {
        match authority(url) {
            Some((host, port)) if self.connect.has(|h| h.fits(&host, port)) => Ok(()),
            Some((host, _)) => Err(Refusal::new(format!("conectarse a {}", host), format!("red:{}", host))),
            None if self.connect == Grant::All && url.contains("://") => Ok(()),
            None => Err(Refusal::new(
                format!("conectarse a '{}': escribe la dirección completa, como https://ejemplo.com/ruta", url),
                "red",
            )),
        }
    }

    fn run(&self, program: &str) -> Result<(), Refusal> {
        let same = |allowed: &String| {
            let is_path = |p: &str| p.contains(['/', '\\']);
            if is_path(allowed) || is_path(program) {
                let real = |p: &str| is_path(p).then(|| Path::new(p).canonicalize().ok()).flatten();
                return real(allowed).is_some() && real(allowed) == real(program);
            }
            if cfg!(windows) {
                let bare = |p: &str| p.to_lowercase().trim_end_matches(".exe").to_string();
                return bare(allowed) == bare(program);
            }
            allowed == program
        };
        if self.run.has(same) {
            return Ok(());
        }
        Err(Refusal::new(format!("ejecutar '{}'", program), format!("ejecutar:{}", program)))
    }

    /// Any of the names of a language allows it.
    fn language(&self, programs: &[String]) -> Result<(), Refusal> {
        match programs.iter().any(|p| self.run(p).is_ok()) {
            true => Ok(()),
            false => self.run(&programs[0]),
        }
    }

    fn has_env(&self, name: &str) -> bool {
        self.env.has(|n| if cfg!(windows) { n.eq_ignore_ascii_case(name) } else { n == name })
    }

    fn env(&self, name: &str) -> Result<(), Refusal> {
        if self.has_env(name) || name == crate::modules::BUNDLE_DIR_VAR {
            return Ok(());
        }
        Err(Refusal::new(format!("ver la variable de entorno '{}'", name), format!("entorno:{}", name)))
    }

    fn window(&self) -> Result<(), Refusal> {
        if self.window {
            Ok(())
        } else {
            Err(Refusal::new("abrir ventanas ni mostrar avisos", "ventana"))
        }
    }

    /// The browser would send to that site whatever the address says.
    fn open_page(&self, url: &str) -> Result<(), Refusal> {
        let own = authority(url).is_some_and(|(host, port)| {
            matches!(host.as_str(), "127.0.0.1" | "localhost") && self.serve.has(|d| d.port == port)
        });
        if own {
            Ok(())
        } else {
            self.connect(url)
        }
    }
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

// ---------- For what happens after the call ----------

/// Whether a file may be read. The caller has the turn.
pub fn may_read(path: &Path) -> bool {
    active().is_none_or(|p| p.read(path).is_ok())
}

/// Whether a request, or a redirect in the middle of it, may go there.
pub fn may_connect(url: &str) -> Result<(), String> {
    active().map_or(Ok(()), |p| p.connect(url).map_err(String::from))
}

/// Whether a server may open there, once its options are known.
pub fn may_serve(door: SocketAddr) -> Result<(), Refusal> {
    active().map_or(Ok(()), |p| p.serve(door))
}

/// Whether the code of another language may run with that program.
pub fn may_run(program: &str) -> Result<(), Refusal> {
    active().map_or(Ok(()), |p| p.run(program))
}

/// The path to open instead of a given one and whether only to read, in a confined program.
pub fn database(path: &str) -> Result<Option<(PathBuf, bool)>, String> {
    active().map_or(Ok(None), |p| p.database(path).map_err(String::from))
}

/// Whether a query may open another file, to read it and write on it.
pub fn attach(path: Option<&str>) -> Result<(), String> {
    let Some(allowed) = active() else {
        return Ok(());
    };
    // Its name comes from a calculation, or SQLite reads it in its own way.
    let odd = |p: &str| p.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:"));
    let Some(path) = path.filter(|p| !odd(p)) else {
        return Err(Refusal::new("abrir otra base desde una consulta sin escribir ahí su nombre", "").into());
    };
    match allowed.database(path)? {
        Some((_, true)) => Err(Refusal::new(format!("escribir en '{}'", path), format!("escribir:{}", path)).into()),
        _ => Ok(()),
    }
}

/// The hosts of a page's own requests, for its content policy.
pub fn page_hosts() -> Option<String> {
    let allowed = active()?;
    Some(match &allowed.connect {
        Grant::All => "*".into(),
        Grant::Only(hosts) => {
            let show = |h: &Host| match h.port {
                Some(port) => format!("{}:{}", h.name, port),
                None => format!("{0} {0}:*", h.name),
            };
            hosts.iter().map(show).collect::<Vec<_>>().join(" ")
        }
    })
}

/// A program started by a confined one only sees the variables that it needs to work and
/// the ones that were allowed.
pub fn clean_env(command: &mut Command) {
    let Some(allowed) = active() else {
        return;
    };
    const BASIC: [&str; 22] = [
        "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "TERM", "TMPDIR",
        "TEMP", "TMP", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "PATHEXT", "USERPROFILE",
        "APPDATA", "LOCALAPPDATA", "PROGRAMFILES", "PROGRAMDATA",
    ];
    command.env_clear();
    for (name, value) in std::env::vars_os() {
        let known = name.to_string_lossy();
        if BASIC.iter().any(|b| b.eq_ignore_ascii_case(&known)) || allowed.has_env(&known) {
            command.env(&name, value);
        }
    }
}

thread_local! {
    /// Why the last query was refused: SQLite only says "not authorized".
    static LAST: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn note_refusal(why: String) {
    LAST.set(Some(why));
}

pub fn take_refusal() -> Option<String> {
    LAST.take()
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbrix_ast::natives::NATIVES;

    /// A new native must say here what it touches. Look at `needs`.
    #[test]
    fn every_native_says_what_it_needs() {
        for native in NATIVES {
            let name = match native.module {
                "" => native.name.to_string(),
                module => format!("{}.{}", module, native.name),
            };
            assert!(needs(&name).is_some(), "falta decir qué toca '{name}' en permissions.rs");
        }
        assert!(needs("fs.nueva").is_none());
    }

    fn allowed(items: &[(&str, &str)]) -> Permissions {
        let mut out = Permissions::default();
        for (kind, value) in items {
            let value = (!value.is_empty()).then_some(*value);
            out.allow(kind, value, &std::env::temp_dir()).unwrap();
        }
        out
    }

    #[test]
    fn addresses_have_a_single_meaning() {
        let p = allowed(&[("red", "api.ejemplo.com"), ("red", "localhost:3000"), ("red", "*.b.cl"), ("red", "[::1]:80")]);
        for good in [
            "https://api.ejemplo.com/a?b=c@d", "http://API.ejemplo.com:8080", "http://localhost:3000/x",
            "https://x.y.b.cl", "http://[::1]/", "https://api.ejemplo.com#x", "HTTPS://api.ejemplo.com?x",
        ] {
            assert!(p.connect(good).is_ok(), "{good}");
        }
        for bad in [
            "https://otro.com", "https://api.ejemplo.com.otro.com", "https://api.ejemplo.com@otro.com/",
            "https://otro.com#@api.ejemplo.com", "https://otro.com\\@api.ejemplo.com", "https://api.ejemplo.com\\.otro.com",
            "http://localhost", "http://localhost:3001", "https://b.cl", "https://xb.cl", "http://api.ejemplo.com:80:90",
            "api.ejemplo.com/x", "//api.ejemplo.com", "https:api.ejemplo.com", "https:///api.ejemplo.com",
            "ftp://api.ejemplo.com", "file:///etc/passwd", "https://api.ejemplo.com%2f.otro.com", "https:// api.ejemplo.com",
            "https://api.ejemplo.com\r\nHost: x", "https://api.ejemplo.com.", "http://[::1", "http://[::2]/",
            "https://ａpi.ejemplo.com", "",
        ] {
            assert!(p.connect(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn permissions_are_written_with_care() {
        let base = std::env::temp_dir();
        let mut p = Permissions::default();
        for (kind, value) in [
            ("lee", Some("x")), ("leer", Some("")), ("servir", Some("x")), ("servir", Some("70000")),
            ("red", Some("https://a.com")), ("red", Some("a.com/x")), ("red", Some("*")), ("ventana", Some("x")),
        ] {
            assert!(p.allow(kind, value, &base).is_err(), "{kind}:{value:?}");
        }
        assert!(p.allow("lee", None, &base).unwrap_err().contains("'leer'"));
        assert!(p.serve == Grant::default() && p.connect == Grant::default());
    }

    #[test]
    fn a_port_is_only_for_this_computer() {
        let may = |p: &Permissions, door: &str| p.serve(door.parse().unwrap()).is_ok();
        let p = allowed(&[("servir", "8080")]);
        assert!(may(&p, "127.0.0.1:8080") && may(&p, "[::1]:8080"));
        assert!(!may(&p, "127.0.0.1:8081") && !may(&p, "0.0.0.0:8080") && !may(&p, "192.168.1.5:8080"));
        let p = allowed(&[("servir", "0.0.0.0:8080")]);
        assert!(may(&p, "0.0.0.0:8080") && !may(&p, "0.0.0.0:80") && !may(&p, "[::]:8080"));
        assert!(may(&allowed(&[("servir", "")]), "0.0.0.0:1"));
        assert!(!may(&allowed(&[]), "127.0.0.1:0"));
    }

    #[test]
    fn a_program_is_the_one_with_that_name() {
        let p = allowed(&[("ejecutar", "git")]);
        assert!(p.run("git").is_ok());
        for other in ["./git", "/tmp/git", "git ", "gitk", "sh", ""] {
            assert!(p.run(other).is_err(), "{other}");
        }
        assert!(allowed(&[]).run("git").is_err());
        assert!(allowed(&[("ejecutar", "")]).run("git").is_ok());
    }

    #[test]
    fn paths_stay_inside_whatever_they_say() {
        let root = std::env::temp_dir().join(format!("umbrix_permisos_{}", std::process::id()));
        fs::create_dir_all(root.join("datos/sub")).unwrap();
        fs::create_dir_all(root.join("datos2")).unwrap();
        fs::write(root.join("secreto.txt"), "x").unwrap();
        let mut p = Permissions::default();
        p.allow("leer", Some("datos"), &root).unwrap();
        p.allow("escribir", Some("datos"), &root).unwrap();
        p.allow("escribir", Some("nueva"), &root).unwrap();
        p.protect(&root);
        let at = |rel: &str| root.join(rel);
        for good in ["datos", "datos/a.txt", "datos/no/existe/a", "datos/sub/../a.txt", "datos/./sub"] {
            assert!(p.read(&at(good)).is_ok(), "{good}");
            assert!(p.write(&at(good)).is_ok(), "{good}");
        }
        assert!(p.write(&at("nueva/a.txt")).is_ok());
        for bad in [
            "secreto.txt", "datos/../secreto.txt", "datos/sub/../../secreto.txt", "datos/no/../../secreto.txt",
            "datos2/a", "datos2", ".", "", "datos/..",
        ] {
            assert!(p.read(&at(bad)).is_err(), "{bad}");
            assert!(p.write(&at(bad)).is_err(), "{bad}");
        }
        assert!(p.read(&at("nueva/a.txt")).is_err());
        // Its own code, even with permission to write there.
        for code in ["datos/x.urx", "datos/X.URX", "datos/umbrix.toml", "datos/.git/hooks/pre-commit"] {
            assert!(p.write(&at(code)).is_err(), "{code}");
            assert!(p.rename(&at("datos/a.txt"), &at(code)).is_err(), "{code}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&root, at("datos/afuera")).unwrap();
            symlink(at("secreto.txt"), at("datos/enlace")).unwrap();
            symlink(at("nuevo.txt"), at("datos/colgado")).unwrap();
            for link in ["datos/afuera/secreto.txt", "datos/enlace", "datos/colgado", "datos/afuera/x/y"] {
                assert!(p.read(&at(link)).is_err(), "{link}");
                assert!(p.write(&at(link)).is_err(), "{link}");
            }
            // The link itself is inside, and may be removed.
            assert!(p.remove(&at("datos/enlace")).is_ok());
            assert!(p.remove(&at("datos/afuera/secreto.txt")).is_err());
            assert!(!inside(&Grant::All, Path::new("/proc/self/environ")));
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
