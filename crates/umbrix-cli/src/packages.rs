//! Packages: `umbrix add`, `install` and `actualizar`. `umbrix.toml` says what the project
//! asks for and `umbrix.lock` which commit of each one it uses, so that everybody who
//! clones the project gets the same code.

use crate::libraries::{self, Library};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use umbrix_eval::modules::PACKAGES_DIR;
use umbrix_eval::native_crypto;

const MANIFEST: &str = "umbrix.toml";
const LOCK: &str = "umbrix.lock";
/// Inside each package: the commit it was downloaded from.
const COMMIT_FILE: &str = ".umbrix_commit";
/// Folder with repositories that stands for GitHub in the tests. Only a folder of this
/// computer is accepted, and every download from it says so.
const TEST_SOURCE_VAR: &str = "UMBRIX_PAQUETES_DE_PRUEBA";

/// `github:usuario/repositorio@v1.2`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    owner: String,
    repo: String,
    /// A tag, a branch or a commit. The main branch when it is missing.
    version: Option<String>,
}

fn is_safe_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn is_commit(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.chars().all(|c| c.is_ascii_hexdigit())
}

impl Spec {
    pub fn read(text: &str) -> Result<Self, String> {
        let rest = text.strip_prefix("github:").ok_or_else(|| {
            format!(
                "'{}' no es un paquete válido: Umbrix todavía no tiene un registro central. Usa 'github:usuario/repositorio', o 'python:numpy' y 'node:lodash' para bibliotecas de otros lenguajes.",
                text
            )
        })?;
        let (place, version) = match rest.split_once('@') {
            Some((place, version)) => (place, Some(version)),
            None => (rest, None),
        };
        // Each part of a version like `release/1.0` follows the rules of a name.
        let good_version = version.is_none_or(|v| {
            !v.contains("..") && v.split('/').all(is_safe_name)
        });
        match place.split_once('/') {
            Some((owner, repo)) if good_version => {
                let repo = repo.strip_suffix(".git").unwrap_or(repo);
                if is_safe_name(owner) && is_safe_name(repo) {
                    return Ok(Self {
                        owner: owner.into(),
                        repo: repo.into(),
                        version: version.map(String::from),
                    });
                }
            }
            _ => {}
        }
        Err(format!(
            "'{}' no es válido. Usa 'github:usuario/repositorio' o 'github:usuario/repositorio@versión'.",
            text
        ))
    }

    fn same_repo(&self, other: &Self) -> bool {
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        same(&self.owner, &other.owner) && same(&self.repo, &other.repo)
    }

    fn url(&self) -> Result<String, String> {
        let Some(folder) = std::env::var_os(TEST_SOURCE_VAR) else {
            return Ok(format!("https://github.com/{}/{}.git", self.owner, self.repo));
        };
        let folder = PathBuf::from(folder);
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(format!(
                "{} debe ser una carpeta de este equipo, con su ruta completa",
                TEST_SOURCE_VAR
            ));
        }
        eprintln!("Aviso: paquetes de prueba desde '{}'", folder.display());
        let path = folder.join(&self.owner).join(&self.repo);
        Ok(path.to_string_lossy().into_owned())
    }
}

impl std::fmt::Display for Spec {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "github:{}/{}", self.owner, self.repo)?;
        match &self.version {
            Some(v) => write!(f, "@{}", v),
            None => Ok(()),
        }
    }
}

// ---------- umbrix.toml ----------

/// Entries of the `[dependencies]` table as (name, value without quotes).
fn dependencies(toml: &str) -> Vec<(&str, &str)> {
    table(toml, "dependencies")
}

/// The same for any table.
pub fn table<'t>(toml: &'t str, name: &str) -> Vec<(&'t str, &'t str)> {
    toml.lines()
        .map(str::trim)
        .skip_while(|l| l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) != Some(name))
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim().trim_matches('"')))
        .collect()
}

fn read_dependencies(toml: &str) -> Result<Vec<(String, Spec)>, String> {
    dependencies(toml)
        .into_iter()
        .map(|(name, value)| {
            // It becomes the name of a folder.
            if !is_safe_name(name) {
                return Err(format!("'{}' no sirve como nombre de un paquete", name));
            }
            Ok((name.to_string(), Spec::read(value)?))
        })
        .collect()
}

/// The packages of a project whose exact version is not noted, with their lines.
pub fn unlocked(root: &Path) -> Vec<(String, usize)> {
    let toml = fs::read_to_string(root.join(MANIFEST)).unwrap_or_default();
    let lock = fs::read_to_string(root.join(LOCK)).ok().and_then(|t| read_lock(&t).ok()).unwrap_or_default();
    dependencies(&toml)
        .into_iter()
        .filter(|(name, _)| !lock.contains_key(*name))
        .map(|(name, _)| {
            let is_it = |l: &str| l.split_once('=').is_some_and(|(k, _)| k.trim() == name);
            let line = toml.lines().position(is_it).map_or(1, |i| i + 1);
            (name.to_string(), line)
        })
        .collect()
}

fn with_dependency(toml: &str, name: &str, spec: &Spec) -> String {
    with_entry(toml, "dependencies", name, &spec.to_string())
}

/// Adds an entry to a table, in the place of the one with the same name if there is one.
pub fn with_entry(toml: &str, table: &str, name: &str, value: &str) -> String {
    let is_bare = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let name = match name.chars().all(is_bare) || table == "dependencies" {
        true => name.to_string(),
        false => format!("\"{}\"", name),
    };
    let header = format!("[{}]", table);
    let entry = format!("{} = \"{}\"", name, value);
    let mut inside = false;
    let mut found = false;
    let mut lines: Vec<String> = Vec::new();
    for line in toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == header;
        }
        let key = line.split_once('=').map(|(k, _)| k.trim());
        if inside && key == Some(&name) && !trimmed.starts_with('#') {
            found = true;
            lines.push(entry.clone());
        } else {
            lines.push(line.to_string());
        }
    }
    if !found {
        match lines.iter().position(|l| l.trim() == header) {
            Some(at) => lines.insert(at + 1, entry),
            None => lines.extend([String::new(), header, entry]),
        }
    }
    lines.join("\n") + "\n"
}

// ---------- umbrix.lock ----------

#[derive(Debug, Clone, PartialEq)]
struct Locked {
    spec: Spec,
    commit: String,
}

type Lock = BTreeMap<String, Locked>;

fn read_lock(text: &str) -> Result<Lock, String> {
    let broken = |line: usize| {
        format!(
            "{} está dañado en la línea {}. Bórralo y ejecuta 'umbrix install' para crearlo de nuevo.",
            LOCK, line
        )
    };
    let mut out = Lock::new();
    let mut entry: BTreeMap<&str, &str> = BTreeMap::new();
    let ending = "[[paquete]]";
    for (i, line) in text.lines().chain([ending]).enumerate() {
        let line = line.trim();
        if line == ending {
            if entry.is_empty() {
                continue;
            }
            let get = |key: &str| entry.get(key).copied().ok_or_else(|| broken(i + 1));
            let (name, commit) = (get("nombre")?, get("commit")?);
            let spec = Spec::read(get("origen")?).map_err(|_| broken(i + 1))?;
            if !is_safe_name(name) || !is_commit(commit) {
                return Err(broken(i + 1));
            }
            let commit = commit.to_string();
            out.insert(name.to_string(), Locked { spec, commit });
            entry.clear();
        } else if !line.is_empty() && !line.starts_with('#') {
            let (key, value) = line.split_once('=').ok_or_else(|| broken(i + 1))?;
            entry.insert(key.trim(), value.trim().trim_matches('"'));
        }
    }
    Ok(out)
}

fn write_lock(lock: &Lock) -> String {
    let mut out = String::from(
        "# Lo escribe Umbrix: la versión exacta de cada paquete. Guárdalo junto al proyecto.\n",
    );
    for (name, l) in lock {
        out.push_str(&format!(
            "\n[[paquete]]\nnombre = \"{}\"\norigen = \"{}\"\ncommit = \"{}\"\n",
            name, l.spec, l.commit
        ));
    }
    out
}

// ---------- Downloads ----------

fn git<S: AsRef<OsStr>>(folder: &Path, args: &[S]) -> Result<Output, String> {
    Command::new("git")
        // A link in a package could lead anywhere in the computer: it becomes a text file.
        .args(["-c", "core.symlinks=false", "-c", "advice.detachedHead=false"])
        .args(["-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(folder)
        // Never wait for a password that nobody will write.
        .env("GIT_TERMINAL_PROMPT", "0")
        // The repository of the project must not take part.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .map_err(|e| format!("No se pudo ejecutar git: {}. Instálalo desde https://git-scm.com", e))
}

/// Removes a folder of ours, even if git left files that cannot be written.
pub fn remove_folder(path: &Path) {
    #[cfg(windows)]
    {
        fn unlock(path: &Path) {
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                let path = entry.path();
                if let Ok(meta) = fs::symlink_metadata(&path) {
                    if meta.is_dir() {
                        unlock(&path);
                    }
                    let mut permissions = meta.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    permissions.set_readonly(false);
                    let _ = fs::set_permissions(&path, permissions);
                }
            }
        }
        unlock(path);
    }
    let _ = fs::remove_dir_all(path);
}

/// The commit that an installed package comes from.
fn installed_commit(name: &str) -> Option<String> {
    let folder = Path::new(PACKAGES_DIR).join(name);
    if let Ok(text) = fs::read_to_string(folder.join(COMMIT_FILE)) {
        return Some(text.trim().to_string());
    }
    // Umbrix 1.3 kept the whole repository.
    let repo = folder.join(".git");
    if !repo.is_dir() {
        return None;
    }
    let args = [OsStr::new("--git-dir"), OsStr::new(".git"), OsStr::new("rev-parse"), OsStr::new("HEAD")];
    let out = git(&folder, &args).ok()?;
    let commit = String::from_utf8_lossy(&out.stdout).trim().to_string();
    is_commit(&commit).then_some(commit)
}

/// Packages that took the place of what there was. The change can still be undone.
#[derive(Default)]
struct Placed(Vec<(PathBuf, Option<PathBuf>)>);

impl Placed {
    fn keep(self) {
        for old in self.0.iter().filter_map(|(_, old)| old.as_ref()) {
            remove_folder(old);
        }
    }

    fn undo(self) {
        for (place, old) in self.0.into_iter().rev() {
            remove_folder(&place);
            if let Some(old) = old {
                let _ = fs::rename(old, place);
            }
        }
    }
}

/// Downloads a package to its folder: the given commit, or the last one of its version.
/// Returns the commit.
fn download(name: &str, spec: &Spec, commit: Option<&str>, placed: &mut Placed) -> Result<String, String> {
    let url = spec.url()?;
    let packages = Path::new(PACKAGES_DIR);
    fs::create_dir_all(packages)
        .map_err(|e| format!("No se pudo crear {}: {}", PACKAGES_DIR, e))?;
    // Prepared aside: a failed download leaves the installed one as it was.
    let id = native_crypto::uuid_v4()?;
    let fresh = packages.join(format!(".nuevo-{}", id));
    let result = fetch(&fresh, &url, spec, commit).and_then(|commit| {
        remove_folder(&fresh.join(".git"));
        let explain = |e| format!("No se pudo instalar '{}': {}", name, e);
        fs::write(fresh.join(COMMIT_FILE), format!("{}\n", commit)).map_err(explain)?;
        let place = packages.join(name);
        let old = packages.join(format!(".viejo-{}", id));
        let had_one = place.exists();
        if had_one {
            fs::rename(&place, &old).map_err(explain)?;
        }
        let moved = fs::rename(&fresh, &place).map_err(explain);
        if moved.is_err() && had_one {
            let _ = fs::rename(&old, &place);
        }
        moved?;
        placed.0.push((place, had_one.then_some(old)));
        Ok(commit)
    });
    if fresh.exists() {
        remove_folder(&fresh);
    }
    result
}

fn fetch(folder: &Path, url: &str, spec: &Spec, commit: Option<&str>) -> Result<String, String> {
    fs::create_dir(folder).map_err(|e| format!("No se pudo crear '{}': {}", folder.display(), e))?;
    let run = |args: &[&str]| -> Result<(), String> {
        let out = git(folder, args)?;
        if out.status.success() {
            return Ok(());
        }
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    };
    let failed = |detail: String| format!("No se pudo descargar '{}': {}", spec, explain(&detail));
    run(&["init", "--quiet"]).map_err(failed)?;
    let wanted = commit.or(spec.version.as_deref()).unwrap_or("HEAD");
    // Only that version, without its history. A tag goes before a branch called the same.
    let as_tag = format!("refs/tags/{}", wanted);
    let direct = commit.is_some() || spec.version.is_none();
    let quick = (!direct && run(&["fetch", "--quiet", "--depth", "1", "--", url, &as_tag]).is_ok())
        || run(&["fetch", "--quiet", "--depth", "1", "--", url, wanted]).is_ok();
    if quick {
        run(&["checkout", "--quiet", "--detach", "FETCH_HEAD"]).map_err(failed)?;
    } else {
        // Some servers only give whole branches, and a commit may be written in short.
        let branches = "+refs/heads/*:refs/remotes/origin/*";
        run(&["fetch", "--quiet", "--tags", "--", url, branches]).map_err(failed)?;
        let place = format!("{}^{{commit}}", wanted);
        if run(&["checkout", "--quiet", "--detach", &place]).is_err() {
            return Err(failed(match commit {
                Some(c) => format!(
                    "su autor borró la versión {} que pide {}. Ejecuta 'umbrix actualizar'.",
                    short(c),
                    LOCK
                ),
                None => format!("no tiene la versión '{}'. {}", wanted, versions(folder)),
            }));
        }
    }
    let out = git(folder, &["rev-parse", "HEAD"])?;
    let found = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !is_commit(&found) {
        return Err(failed("git no dijo qué versión descargó".into()));
    }
    match commit {
        Some(asked) if asked != found => Err(failed(format!("se pidió {} y llegó {}", asked, found))),
        _ => Ok(found),
    }
}

/// What git says, for someone who does not know git.
fn explain(detail: &str) -> String {
    let says = |words: &[&str]| words.iter().any(|w| detail.contains(w));
    if says(&["could not read Username", "not found", "does not exist", "not appear to be a git"]) {
        "el repositorio no existe o es privado".into()
    } else if says(&["Could not resolve host", "unable to access", "Failed to connect"]) {
        format!("no hay conexión con GitHub\n{}", detail)
    } else {
        detail.to_string()
    }
}

/// The last versions of a repository, once its tags have been downloaded.
fn versions(folder: &Path) -> String {
    let tags = git(folder, &["tag", "--sort=-version:refname"]);
    let tags = tags.map(|out| String::from_utf8_lossy(&out.stdout).to_string());
    let tags = tags.unwrap_or_default();
    let last: Vec<&str> = tags.lines().take(8).collect();
    if last.is_empty() {
        "No publica versiones: quita '@...' para usar la última.".into()
    } else {
        format!("Tiene: {}", last.join(", "))
    }
}

// ---------- Commands ----------

enum Freshness<'a> {
    /// Exactly what the lock says.
    Locked,
    /// The last version of these packages, or of all of them if there are none.
    Newest(&'a [String]),
}

struct Change {
    name: String,
    before: Option<String>,
    after: String,
}

/// Leaves in place the packages of `wanted` and the ones that those need. The lock is
/// changed to match.
fn synchronize(
    wanted: &[(String, Spec)],
    lock: &mut Lock,
    freshness: &Freshness,
) -> Result<Vec<Change>, String> {
    let mut placed = Placed::default();
    let result = place_all(wanted, lock, freshness, &mut placed);
    // What the lock asks for is right even if something else could not be downloaded.
    if result.is_ok() || matches!(freshness, Freshness::Locked) {
        placed.keep();
    } else {
        placed.undo();
    }
    result
}

fn place_all(
    wanted: &[(String, Spec)],
    lock: &mut Lock,
    freshness: &Freshness,
    placed: &mut Placed,
) -> Result<Vec<Change>, String> {
    let mut done: BTreeMap<String, (Spec, String)> = BTreeMap::new();
    let mut changes = Vec::new();
    let mut pending: Vec<(String, Spec, String)> = wanted
        .iter()
        .map(|(name, spec)| (name.clone(), spec.clone(), "tu proyecto".to_string()))
        .collect();
    pending.reverse();
    // The ones of the project come out first, so they decide.
    while let Some((name, spec, asked_by)) = pending.pop() {
        if let Some((known, first)) = done.get(&name) {
            if first != "tu proyecto" && *known != spec || !known.same_repo(&spec) {
                return Err(format!(
                    "'{}' se pide de dos formas: {} ({}) y {} ({}). Escribe en umbrix.toml la que quieres.",
                    name, known, first, spec, asked_by
                ));
            }
            continue;
        }
        let renew = match freshness {
            Freshness::Locked => false,
            Freshness::Newest(names) => names.is_empty() || names.contains(&name),
        };
        let locked = lock.get(&name).filter(|l| l.spec == spec && !renew);
        let locked = locked.map(|l| l.commit.clone());
        let before = installed_commit(&name);
        let commit = match &locked {
            Some(commit) if before.as_ref() == Some(commit) => commit.clone(),
            _ => {
                let commit = download(&name, &spec, locked.as_deref(), placed)?;
                if before.as_ref() != Some(&commit) {
                    changes.push(Change {
                        name: name.clone(),
                        before,
                        after: commit.clone(),
                    });
                }
                commit
            }
        };
        let own = Path::new(PACKAGES_DIR).join(&name).join(MANIFEST);
        let own = fs::read_to_string(own).unwrap_or_default();
        let needs = read_dependencies(&own).map_err(|e| format!("En el paquete '{}': {}", name, e))?;
        let label = format!("el paquete '{}'", name);
        pending.splice(0..0, needs.into_iter().map(|(n, s)| (n, s, label.clone())));
        lock.insert(name.clone(), Locked { spec: spec.clone(), commit });
        done.insert(name, (spec, asked_by));
    }
    lock.retain(|name, _| done.contains_key(name));
    Ok(changes)
}

fn load_lock() -> Result<Lock, String> {
    match fs::read_to_string(LOCK) {
        Ok(text) => read_lock(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Lock::new()),
        Err(e) => Err(format!("No se pudo leer {}: {}", LOCK, e)),
    }
}

fn save_lock(lock: &Lock) -> Result<(), String> {
    let text = write_lock(lock);
    if fs::read_to_string(LOCK).is_ok_and(|now| now == text) {
        return Ok(());
    }
    fs::write(LOCK, text).map_err(|e| format!("No se pudo escribir {}: {}", LOCK, e))
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// Changes umbrix.toml, or makes a new one. If the change fails, it stays as it was.
pub fn save_manifest(change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let manifest = match fs::read_to_string(MANIFEST) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!(
            "[project]\nname = \"mi_app\"\nversion = \"0.1.0\"\nentry = \"src/main.urx\"\numbrix = \"{}\"\n",
            env!("CARGO_PKG_VERSION")
        ),
        Err(e) => return Err(format!("No se pudo leer {}: {}", MANIFEST, e)),
    };
    fs::write(MANIFEST, change(&manifest)?)
        .map_err(|e| format!("No se pudo actualizar {}: {}", MANIFEST, e))
}

/// `umbrix add github:usuario/repo[@version]`
pub fn add(text: &str) -> Result<(), String> {
    if let Some(library) = Library::read(text) {
        return libraries::add(&library?);
    }
    let spec = Spec::read(text)?;
    let name = spec.repo.clone();
    let mut lock = load_lock()?;
    save_manifest(|manifest| {
        let manifest = with_dependency(manifest, &name, &spec);
        // Asking for it again brings its last version.
        let renew = [name.clone()];
        synchronize(&read_dependencies(&manifest)?, &mut lock, &Freshness::Newest(&renew))?;
        Ok(manifest)
    })?;
    save_lock(&lock)?;
    println!(
        "Dependencia '{}' agregada a {} ({}). Impórtala con: usar \"{}\"",
        spec,
        MANIFEST,
        short(&lock[&name].commit),
        name
    );
    Ok(())
}

fn read_manifest() -> Result<String, String> {
    fs::read_to_string(MANIFEST).map_err(|e| format!("No se pudo leer {}: {}", MANIFEST, e))
}

/// `umbrix install`: what the lock says, and the last version of what it does not have.
pub fn install() -> Result<(), String> {
    let manifest = read_manifest()?;
    let wanted = read_dependencies(&manifest)?;
    let mut lock = load_lock()?;
    let changes = synchronize(&wanted, &mut lock, &Freshness::Locked)?;
    if !wanted.is_empty() || Path::new(LOCK).exists() {
        save_lock(&lock)?;
    }
    for c in &changes {
        println!("Instalado: {} ({})", c.name, short(&c.after));
    }
    println!("Paquetes instalados: {}", changes.len());
    libraries::install(&manifest)
}

/// `umbrix actualizar [nombre...]`: brings the last commit of each version.
pub fn update(names: &[String]) -> Result<(), String> {
    let wanted = read_dependencies(&read_manifest()?)?;
    let mut lock = load_lock()?;
    if let Some(unknown) = names
        .iter()
        .find(|n| !lock.contains_key(*n) && !wanted.iter().any(|(w, _)| w == *n))
    {
        return Err(format!("El proyecto no usa ningún paquete llamado '{}'", unknown));
    }
    let changes = synchronize(&wanted, &mut lock, &Freshness::Newest(names))?;
    save_lock(&lock)?;
    if changes.is_empty() {
        println!("Los paquetes ya están al día.");
    }
    for c in &changes {
        match &c.before {
            Some(before) => println!("{}: {} -> {}", c.name, short(before), short(&c.after)),
            None => println!("{}: {}", c.name, short(&c.after)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_specs_cannot_escape_the_packages_folder() {
        for (text, shown) in [
            ("github:ana/util", "github:ana/util"),
            ("github:ana/util.git", "github:ana/util"),
            ("github:ana/util@v1.2.0", "github:ana/util@v1.2.0"),
            ("github:ana/util@release/1.0", "github:ana/util@release/1.0"),
        ] {
            assert_eq!(Spec::read(text).unwrap().to_string(), shown);
        }
        for bad in [
            "util",
            "github:util",
            "github:ana/..",
            "github:ana/a/b",
            "github:-x/util",
            "github:ana/a b",
            "github:ana/util@",
            "github:ana/util@--upload-pack=x",
            "github:ana/util@../x",
            "github:ana/util@a..b",
            "github:ana/util@a:b",
            "github:ana/util@a/",
            "github:ana/.git",
        ] {
            assert!(Spec::read(bad).is_err(), "{} debería fallar", bad);
        }
        assert!(read_dependencies("[dependencies]\n../x = \"github:a/b\"").is_err());
    }

    #[test]
    fn dependencies_stay_in_their_table() {
        let util = Spec::read("github:ana/util").unwrap();
        let toml = "[project]\nutil = 1\n[dependencies]\n[otra]\nx = 1\n";
        let out = with_dependency(toml, "util", &util);
        assert_eq!(dependencies(&out), vec![("util", "github:ana/util")]);
        assert_eq!(with_dependency(&out, "util", &util), out);
        // Another version takes the place of the old one.
        let newer = Spec::read("github:ana/util@v2").unwrap();
        let out = with_dependency(&out, "util", &newer);
        assert_eq!(dependencies(&out), vec![("util", "github:ana/util@v2")]);
        assert!(out.contains("util = 1\n"));
        assert!(with_dependency("[project]", "u", &util).contains("[dependencies]\nu = "));
    }

    #[test]
    fn locks_survive_the_round_trip_and_damage_is_reported() {
        let commit = "0123456789abcdef0123456789abcdef01234567".to_string();
        let spec = Spec::read("github:ana/util@v1").unwrap();
        let lock = Lock::from([("util".to_string(), Locked { spec, commit })]);
        let text = write_lock(&lock);
        assert_eq!(read_lock(&text).unwrap(), lock);
        assert_eq!(read_lock("").unwrap(), Lock::new());
        for bad in [
            text.replace("0123456789a", "xyz"),
            text.replace("nombre = \"util\"", "nombre = \"../util\""),
            text.replace("commit = ", "otro = "),
            text.replace("github:", "http:"),
            "<<<<<<< HEAD\n".to_string(),
        ] {
            assert!(read_lock(&bad).unwrap_err().contains("dañado"), "{bad}");
        }
    }
}
