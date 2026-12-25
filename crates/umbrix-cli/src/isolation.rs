//! `--aislado`, `--permitir`, `--tiempo` and `--memoria`: what a program may do and spend.
//! The same can be written in the `[permisos]` table of `umbrix.toml`, or travel inside an
//! app made with `umbrix bundle`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use umbrix_eval::limits;
use umbrix_eval::permissions::{self, Permissions, Source, KINDS};

/// Everything allowed, as if nobody had asked to isolate the program.
pub const EVERYTHING: &str = "--permitir=todo";

const HOW: &str = "umbrix run --aislado --permitir=leer:datos,servir:8080 programa.urx";

/// What was written before the program on the command line.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Flags {
    isolated: bool,
    allowed: Vec<String>,
    time: Option<String>,
    memory: Option<String>,
    /// As they were written, to repeat them to another `umbrix`.
    pub written: Vec<String>,
}

fn is_ours(arg: &str) -> bool {
    let name = arg.split('=').next().unwrap_or(arg);
    matches!(name, "--aislado" | "--permitir" | "--tiempo" | "--memoria")
}

impl Flags {
    fn read(&mut self, arg: &str) -> Result<(), String> {
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.trim())),
            None => (arg, None),
        };
        match (name, value.filter(|v| !v.is_empty())) {
            ("--aislado", None) if value.is_none() => self.isolated = true,
            ("--aislado", _) => return Err(format!("'--aislado' no lleva nada después. Ejemplo: {}", HOW)),
            ("--permitir", Some(items)) => {
                self.allowed.extend(items.split(',').map(|i| i.trim().to_string()))
            }
            ("--permitir", None) => return Err(format!("A '--permitir=' le falta qué. Ejemplo: {}", HOW)),
            ("--tiempo", Some(limit)) => {
                seconds(limit)?;
                self.time = Some(limit.into());
            }
            ("--tiempo", None) => return Err("A '--tiempo=' le falta cuánto, como --tiempo=10s".into()),
            ("--memoria", Some(limit)) => {
                bytes(limit)?;
                self.memory = Some(limit.into());
            }
            _ => return Err("A '--memoria=' le falta cuánta, como --memoria=200MB".into()),
        }
        self.written.push(arg.into());
        Ok(())
    }

    fn isolates(&self) -> bool {
        self.isolated || !self.allowed.is_empty()
    }
}

static FLAGS: OnceLock<Flags> = OnceLock::new();

pub fn flags() -> Flags {
    FLAGS.get().cloned().unwrap_or_default()
}

/// Takes the ones before the program out of `args`, starting at `from`. The ones that come
/// after it would silently be for the program, that would run without any limit.
pub fn take_flags(args: &mut Vec<String>, from: usize) -> Result<(), String> {
    let mut flags = Flags::default();
    while args.get(from).is_some_and(|a| is_ours(a)) {
        flags.read(&args.remove(from))?;
    }
    let after = args.iter().skip(from + 1).take_while(|a| *a != "--");
    if let Some(late) = after.into_iter().find(|a| is_ours(a)) {
        return Err(format!(
            "'{}' va antes del programa: {}\nSi es para tu programa, escribe antes '--'.",
            late, HOW
        ));
    }
    let _ = FLAGS.set(flags);
    Ok(())
}

/// The same for commands without a program that could have its own.
pub fn take_all_flags(args: &mut Vec<String>) -> Result<(), String> {
    let mut flags = Flags::default();
    let mut i = 0;
    while i < args.len() {
        if is_ours(&args[i]) {
            flags.read(&args.remove(i))?;
        } else {
            i += 1;
        }
    }
    let _ = FLAGS.set(flags);
    Ok(())
}

fn seconds(text: &str) -> Result<Duration, String> {
    let digits = text.trim_end_matches(|c: char| c.is_alphabetic());
    let ms = match &text[digits.len()..] {
        "ms" => 1,
        "" | "s" => 1000,
        "m" | "min" => 60_000,
        "h" => 3_600_000,
        _ => 0,
    };
    match digits.parse::<u64>() {
        Ok(n) if n > 0 && ms > 0 => Ok(Duration::from_millis(n.saturating_mul(ms))),
        _ => Err(format!("'{}' no es un tiempo: escribe 500ms, 10s, 5m o 1h", text)),
    }
}

fn bytes(text: &str) -> Result<usize, String> {
    let digits = text.trim_end_matches(|c: char| c.is_alphabetic());
    let unit: usize = match text[digits.len()..].to_ascii_lowercase().as_str() {
        "kb" | "k" => 1 << 10,
        "mb" | "m" => 1 << 20,
        "gb" | "g" => 1 << 30,
        _ => 0,
    };
    match digits.parse::<usize>() {
        Ok(n) if n > 0 && unit > 0 => Ok(n.saturating_mul(unit)),
        _ => Err(format!("'{}' no es una cantidad de memoria: escribe 200MB o 1GB", text)),
    }
}

// ---------- The table of umbrix.toml ----------

/// What a project asks for: `leer:datos`, `ventana`..., with its limits.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Table {
    pub items: Vec<String>,
    pub time: Option<String>,
    pub memory: Option<String>,
}

/// The folder of the project of a file, if it is in one.
pub fn project_of(file: &str) -> Option<PathBuf> {
    let full = Path::new(file).canonicalize().ok()?;
    full.ancestors().skip(1).find(|d| d.join("umbrix.toml").is_file()).map(Path::to_path_buf)
}

/// Reads `[permisos]`. What it does not understand is a mistake: ignoring it would leave the
/// program with other limits than the ones written.
pub fn read_table(toml: &str) -> Result<Option<Table>, String> {
    let mut inside = false;
    let mut found = false;
    let mut out = Table::default();
    let mut lines = toml.lines().enumerate();
    while let Some((i, line)) = lines.next() {
        let mut text = without_comment(line);
        if text.starts_with('[') {
            inside = text.replace(' ', "") == "[permisos]";
            found |= inside;
            continue;
        }
        if !inside || text.is_empty() {
            continue;
        }
        let wrong = |what: &str| format!("umbrix.toml, línea {}: {}", i + 1, what);
        // A list may go on in the next lines.
        while text.contains('[') && !text.ends_with(']') {
            let Some((_, more)) = lines.next() else {
                return Err(wrong("falta cerrar la lista con ']'"));
            };
            text.push(' ');
            text.push_str(&without_comment(more));
        }
        let (kind, value) = text.split_once('=').ok_or_else(|| wrong("se esperaba nombre = valor"))?;
        let (kind, value) = (kind.trim(), value.trim());
        match kind {
            "tiempo" => {
                let limit = value.trim_matches('"').to_string();
                seconds(&limit).map_err(|e| wrong(&e))?;
                out.time = Some(limit);
            }
            "memoria" => {
                let limit = value.trim_matches('"').to_string();
                bytes(&limit).map_err(|e| wrong(&e))?;
                out.memory = Some(limit);
            }
            _ if !KINDS.contains(&kind) => {
                return Err(wrong(&format!("no existe el permiso '{}'. Hay: {}, tiempo, memoria", kind, KINDS.join(", "))))
            }
            _ => match value {
                "true" | "verdadero" => out.items.push(kind.into()),
                "false" | "falso" => {}
                _ => {
                    let values = values(value).ok_or_else(|| {
                        wrong(&format!("escribe {} = [\"uno\", \"otro\"], o true para todo", kind))
                    })?;
                    out.items.extend(values.iter().map(|v| format!("{}:{}", kind, v)));
                }
            },
        }
    }
    Ok(found.then_some(out))
}

fn without_comment(line: &str) -> String {
    let mut in_text = false;
    let end = line.char_indices().find(|(_, c)| {
        in_text ^= *c == '"';
        *c == '#' && !in_text
    });
    line[..end.map_or(line.len(), |(i, _)| i)].trim().to_string()
}

/// `["a", "b"]`, `[8080]`, `"a"` or `8080`.
fn values(text: &str) -> Option<Vec<String>> {
    let list = match text.strip_prefix('[') {
        Some(rest) => rest.strip_suffix(']')?,
        None => text,
    };
    let mut out = Vec::new();
    let mut rest = list.trim();
    while !rest.is_empty() {
        let value;
        (value, rest) = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?,
            None => rest.split_at(rest.find(',').unwrap_or(rest.len())),
        };
        let value = value.trim();
        let is_number = value.bytes().all(|b| b.is_ascii_digit());
        // A Windows path would need its bars twice in real TOML: better to ask for `/`.
        if value.is_empty() || value.contains('\\') || (!list.contains('"') && !is_number) {
            return None;
        }
        out.push(value.to_string());
        rest = rest.trim_start();
        rest = match rest.strip_prefix(',') {
            Some(more) => more.trim_start(),
            None if rest.is_empty() => rest,
            None => return None,
        };
    }
    Some(out)
}

// ---------- Starting ----------

fn table_of(root: Option<&Path>) -> Result<Option<Table>, String> {
    match root.map(|r| fs::read_to_string(r.join("umbrix.toml"))) {
        None => Ok(None),
        Some(Ok(toml)) => read_table(&toml),
        Some(Err(e)) => Err(format!("No se pudo leer umbrix.toml: {}", e)),
    }
}

fn add(permissions: &mut Permissions, item: &str, base: &Path) -> Result<(), String> {
    let (kind, value) = match item.split_once(':') {
        Some((kind, value)) => (kind, Some(value)),
        None => (item, None),
    };
    permissions.allow(kind, value, base)
}

/// What applies to a program: the flags or, without them, the table of its project. Of the
/// table only the person decides: with `--aislado`, a project cannot give itself anything.
fn decide(flags: &Flags, table: Option<&Table>, asks: bool) -> Result<Option<Table>, String> {
    let limits = |from: Option<&Table>| Table {
        items: Vec::new(),
        time: flags.time.clone().or_else(|| from.and_then(|t| t.time.clone())),
        memory: flags.memory.clone().or_else(|| from.and_then(|t| t.memory.clone())),
    };
    if !flags.isolates() {
        return Ok(table.map(|t| Table { items: t.items.clone(), ..limits(table) }));
    }
    if flags.allowed.iter().any(|a| a == "todo") {
        return Ok(None);
    }
    let mut out = limits(None);
    for item in &flags.allowed {
        if item != "proyecto" {
            out.items.push(item.clone());
            continue;
        }
        let table = table.ok_or("'--permitir=proyecto' usa la tabla [permisos] de umbrix.toml, y este programa no la tiene")?;
        out = Table { items: [out.items, table.items.clone()].concat(), ..limits(Some(table)) };
    }
    if let (Some(table), true) = (table, asks && flags.allowed.is_empty()) {
        if !table.items.is_empty() {
            eprintln!(
                "Este proyecto pide: {}. Si confías en él, usa --permitir=proyecto",
                table.items.join(", ")
            );
        }
    }
    Ok(Some(out))
}

fn start(table: &Table, base: &Path, project: Option<&Path>) -> Result<Permissions, String> {
    let mut permissions = Permissions::default();
    for item in &table.items {
        add(&mut permissions, item, base)?;
    }
    if let Some(project) = project {
        permissions.protect(project);
    }
    Ok(permissions)
}

fn set_limits(time: Option<&str>, memory: Option<&str>) -> Result<(), String> {
    if let Some(time) = time {
        limits::limit_time(seconds(time)?, time.into());
    }
    if let Some(memory) = memory {
        limits::limit_memory(bytes(memory)?);
    }
    Ok(())
}

/// Leaves this process with the permissions and limits of a program, just before running it.
pub fn enter(file: &str) -> Result<(), String> {
    let flags = flags();
    let root = project_of(file);
    let table = table_of(root.as_deref())?;
    let Some(applied) = decide(&flags, table.as_ref(), true)? else {
        return set_limits(flags.time.as_deref(), flags.memory.as_deref());
    };
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    // The paths of the table start at the project; the written ones, where the person is.
    let folder = Path::new(file).canonicalize().ok().and_then(|f| f.parent().map(Path::to_path_buf));
    let project = root.as_deref().or(folder.as_deref());
    let from_table = |item: &String| table.as_ref().is_some_and(|t| t.items.contains(item));
    let (theirs, mine): (Vec<String>, Vec<String>) = applied
        .items
        .iter()
        .cloned()
        .partition(|i| from_table(i) && !flags.allowed.contains(i));
    let mut permissions = start(&Table { items: mine, ..Table::default() }, &here, project)?;
    for item in &theirs {
        add(&mut permissions, item, root.as_deref().unwrap_or(&here))?;
    }
    if !flags.isolates() || flags.allowed.iter().any(|a| a == "proyecto") {
        permissions.come_from(Source::Project);
    }
    permissions::confine(permissions);
    set_limits(applied.time.as_deref(), applied.memory.as_deref())
}

// ---------- Apps made with `umbrix bundle` ----------

/// What an app will carry, one per line, or nothing if it has no limits.
pub fn for_bundle(entry: &str) -> Result<Option<String>, String> {
    let root = project_of(entry);
    let table = table_of(root.as_deref())?;
    let flags = flags();
    let Some(applied) = decide(&flags, table.as_ref(), false)? else {
        return match (&flags.time, &flags.memory) {
            (None, None) => Ok(None),
            _ => Err("En una app, '--tiempo' y '--memoria' van junto con '--aislado'".into()),
        };
    };
    // Better to know now than when someone opens the app.
    start(&applied, &std::env::temp_dir(), None)?;
    let time = applied.time.map(|t| format!("tiempo:{}", t));
    let memory = applied.memory.map(|m| format!("memoria:{}", m));
    Ok(Some(applied.items.into_iter().chain(time).chain(memory).collect::<Vec<_>>().join("\n")))
}

/// Applies what an app carries. Its paths start where it is opened, and it can always read
/// the files that it has inside.
pub fn enter_bundle(carried: &str, inside: &Path) -> Result<(), String> {
    let mut table = Table::default();
    for line in carried.lines().filter(|l| !l.is_empty()) {
        match line.split_once(':') {
            Some(("tiempo", limit)) => table.time = Some(limit.into()),
            Some(("memoria", limit)) => table.memory = Some(limit.into()),
            _ => table.items.push(line.into()),
        }
    }
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut permissions = start(&table, &here, None)?;
    permissions.allow("leer", inside.to_str(), &here)?;
    permissions.come_from(Source::App);
    permissions::confine(permissions);
    set_limits(table.time.as_deref(), table.memory.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags_of(line: &str) -> Result<Flags, String> {
        let mut flags = Flags::default();
        line.split_whitespace().try_for_each(|a| flags.read(a)).map(|_| flags)
    }

    #[test]
    fn limits_have_units() {
        assert_eq!(seconds("10s"), Ok(Duration::from_secs(10)));
        assert_eq!(seconds("500ms"), Ok(Duration::from_millis(500)));
        assert_eq!(seconds("2m"), Ok(Duration::from_secs(120)));
        assert_eq!(bytes("200MB"), Ok(200 << 20));
        assert_eq!(bytes("1gb"), Ok(1 << 30));
        for bad in ["", "0s", "-1s", "10x", "s", "1.5s", "10 s", "ñ", "99999999999999999999s"] {
            assert!(seconds(bad).is_err(), "{bad}");
        }
        for bad in ["", "200", "0MB", "MB", "200 MB", "10TB"] {
            assert!(bytes(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_table_is_read_whole_or_not_at_all() {
        let read = |t: &str| read_table(t).map(|t| t.map(|t| t.items.join(" ")));
        assert_eq!(read("[project]\nleer = [\"x\"]\n"), Ok(None));
        assert_eq!(read("[permisos]\n"), Ok(Some("".into())));
        let toml = "[permisos] # todo\nleer = [\"datos\", \"a#b\"] # x\nservir = [8080]\nescribir = \"datos\"\n\
            red = [\n  \"a.com\", # uno\n  \"b.com:80\",\n]\nventana = true\nejecutar = false\n[otra]\nx = 1\n";
        assert_eq!(
            read(toml),
            Ok(Some("leer:datos leer:a#b servir:8080 escribir:datos red:a.com red:b.com:80 ventana".into()))
        );
        let limits = read_table("[permisos]\ntiempo = \"10s\"\nmemoria = \"1GB\"").unwrap().unwrap();
        assert_eq!((limits.time.as_deref(), limits.memory.as_deref()), (Some("10s"), Some("1GB")));
        for bad in ["ler = [\"x\"]", "leer", "leer = x", "leer = [\"a\"", "leer = [\"a\" \"b\"]", "tiempo = 5x", "leer = [\"C:\\\\x\"]", "leer = \"a", "servir = [a]"] {
            assert!(read(&format!("[permisos]\n{bad}\n")).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_project_cannot_give_itself_permissions() {
        let table = Table { items: vec!["leer".into()], time: Some("1h".into()), memory: None };
        let decided = |line: &str, table: Option<&Table>| decide(&flags_of(line).unwrap(), table, false).unwrap();
        // Nobody asked for anything: what the project says.
        assert_eq!(decided("", Some(&table)), Some(table.clone()));
        assert_eq!(decided("", None), None);
        assert_eq!(decided("--aislado", Some(&table)), Some(Table::default()));
        let only = decided("--permitir=servir:80", Some(&table)).unwrap();
        assert_eq!((only.items, only.time), (vec!["servir:80".to_string()], None));
        let both = decided("--aislado --permitir=red:a.cl,proyecto --tiempo=5s", Some(&table)).unwrap();
        assert_eq!((both.items.join(" "), both.time.as_deref()), ("red:a.cl leer".into(), Some("5s")));
        assert_eq!(decided("--permitir=todo", Some(&table)), None);
        assert!(decide(&flags_of("--permitir=proyecto").unwrap(), None, false).is_err());
        for bad in ["--aislado=si", "--permitir", "--permitir=", "--tiempo", "--tiempo=x", "--memoria=5"] {
            assert!(flags_of(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn flags_after_the_program_are_not_ignored() {
        let take = |line: &str| {
            let mut args: Vec<String> = line.split(' ').map(String::from).collect();
            take_flags(&mut args, 1).map(|_| args.join(" "))
        };
        assert_eq!(take("run --aislado --tiempo=5s x.urx a --b"), Ok("run x.urx a --b".into()));
        assert!(take("run x.urx --aislado").unwrap_err().contains("antes del programa"));
        assert!(take("run x.urx a --permitir=leer").is_err());
        assert_eq!(take("run x.urx -- --aislado"), Ok("run x.urx -- --aislado".into()));
    }
}
