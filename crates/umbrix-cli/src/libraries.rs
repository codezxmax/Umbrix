//! Libraries of other languages in a project: `umbrix add python:numpy` and
//! `umbrix add node:lodash`. The tables `[python]` and `[node]` of umbrix.toml say which
//! ones, and pip and npm leave them in the folder of the packages, only for this project.

use crate::packages::{remove_folder, save_manifest, table, with_entry};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use umbrix_eval::modules::{NODE_DIR, PACKAGES_DIR, PYTHON_DIR};
use umbrix_eval::{library_program, native_crypto, Lang};

/// Inside each folder: what was asked for the last time.
const ASKED_FILE: &str = ".umbrix_pedido";

/// A library and the version that is wanted. The last one when it is `*`.
#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    lang: Lang,
    name: String,
    version: String,
}

fn is_name(lang: Lang, name: &str) -> bool {
    let part = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match (lang, name.strip_prefix('@')) {
        (Lang::Js, Some(scoped)) => scoped.split_once('/').is_some_and(|(a, b)| part(a) && part(b)),
        _ => part(name),
    }
}

fn is_version(version: &str) -> bool {
    !version.is_empty()
        && !version.starts_with('-')
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".*+!<>=~^, -".contains(c))
}

impl Library {
    /// Reads `python:numpy` or `node:lodash@4.17.21`. Nothing if it is a package of Umbrix.
    pub fn read(text: &str) -> Option<Result<Self, String>> {
        let (lang, rest) = text.split_once(':')?;
        let lang = Lang::named(lang)?;
        // The first letter may be the `@` of a scope.
        let at = rest.char_indices().skip(1).find(|(_, c)| *c == '@').map(|(i, _)| i);
        let (name, version) = match at {
            Some(at) => (&rest[..at], &rest[at + 1..]),
            None => (rest, "*"),
        };
        Some(Self::new(lang, name, version))
    }

    fn new(lang: Lang, name: &str, version: &str) -> Result<Self, String> {
        if !is_name(lang, name) || !is_version(version) {
            return Err(format!(
                "'{}' con versión '{}' no es una biblioteca de {}. Usa '{}:nombre' o '{}:nombre@1.2.3'",
                name,
                version,
                lang.title(),
                lang.source(),
                lang.source()
            ));
        }
        Ok(Self {
            lang,
            name: name.into(),
            version: version.trim().into(),
        })
    }

    /// As pip or npm want it.
    fn requested(&self) -> String {
        let version = self.version.as_str();
        match self.lang {
            Lang::Python if version == "*" => self.name.clone(),
            Lang::Python if version.starts_with(|c: char| c.is_ascii_digit()) => {
                format!("{}=={}", self.name, version)
            }
            Lang::Python => format!("{}{}", self.name, version),
            Lang::Js => format!("{}@{}", self.name, version),
        }
    }
}

/// The libraries that umbrix.toml asks for in a language.
fn declared(toml: &str, lang: Lang) -> Result<Vec<Library>, String> {
    table(toml, lang.source())
        .into_iter()
        .map(|(name, version)| Library::new(lang, name.trim_matches('"'), version))
        .collect()
}

fn folder(lang: Lang) -> PathBuf {
    let inside = match lang {
        Lang::Python => PYTHON_DIR,
        // npm makes `node_modules` inside of the one it is given.
        Lang::Js => NODE_DIR.trim_end_matches("/node_modules"),
    };
    Path::new(PACKAGES_DIR).join(inside)
}

/// Leaves in place what umbrix.toml asks for in a language. Tells whether it did something.
fn synchronize(lang: Lang, wanted: &[Library]) -> Result<bool, String> {
    let folder = folder(lang);
    let list: Vec<String> = wanted.iter().map(Library::requested).collect();
    let asked = list.join("\n");
    let note = folder.join(ASKED_FILE);
    if wanted.is_empty() || fs::read_to_string(&note).is_ok_and(|before| before == asked) {
        return Ok(false);
    }
    // Prepared aside: a failure leaves what there was, and nothing remains of old versions.
    let fresh = Path::new(PACKAGES_DIR).join(format!(".nuevo-{}", native_crypto::uuid_v4()?));
    fs::create_dir_all(&fresh).map_err(|e| format!("No se pudo crear '{}': {}", fresh.display(), e))?;
    let done = download(lang, &list, &fresh).and_then(|_| {
        let explain = |e| format!("No se pudo cambiar '{}': {}", folder.display(), e);
        fs::write(fresh.join(ASKED_FILE), &asked).map_err(explain)?;
        if folder.exists() {
            remove_folder(&folder);
        }
        fs::rename(&fresh, &folder).map_err(explain)
    });
    if fresh.exists() {
        remove_folder(&fresh);
    }
    done.map(|_| true)
}

/// Runs pip or npm, which show their own messages.
fn download(lang: Lang, list: &[String], folder: &Path) -> Result<(), String> {
    let mut command = match lang {
        Lang::Python => {
            let mut command = Command::new(library_program(lang)?);
            command
                .args(["-m", "pip", "install", "--disable-pip-version-check", "--no-input"])
                .env("PIP_ROOT_USER_ACTION", "ignore")
                .args(["--quiet", "--target"])
                .arg(folder);
            command
        }
        Lang::Js => {
            library_program(lang)?;
            let mut command = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" });
            command
                .args(["install", "--no-audit", "--no-fund", "--loglevel", "error", "--prefix"])
                .arg(folder);
            command
        }
    };
    let tool = if lang == Lang::Python { "pip" } else { "npm" };
    println!("Instalando de {}: {}", lang.title(), list.join(", "));
    let done = command
        .args(list)
        .status()
        .map_err(|e| format!("No se pudo ejecutar {}: {}", tool, e))?;
    if !done.success() {
        return Err(format!(
            "{} no pudo instalar {}. Su mensaje está más arriba",
            tool,
            list.join(", ")
        ));
    }
    Ok(())
}

/// The version that was really installed, to ask for the same one everywhere.
fn installed_version(library: &Library) -> Option<String> {
    let folder = folder(library.lang);
    match library.lang {
        Lang::Js => {
            let about = folder.join("node_modules").join(&library.name).join("package.json");
            let text = fs::read_to_string(about).ok()?;
            let (_, rest) = text.split_once("\"version\"")?;
            rest.split('"').nth(1).map(String::from)
        }
        Lang::Python => {
            // `python_dateutil-2.9.0.dist-info`
            let plain = |s: &str| s.to_ascii_lowercase().replace(['-', '.'], "_");
            fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let (package, version) = name.strip_suffix(".dist-info")?.rsplit_once('-')?;
                (plain(package) == plain(&library.name)).then(|| version.to_string())
            })
        }
    }
    .filter(|v| is_version(v))
}

/// `umbrix add python:numpy`
pub fn add(library: &Library) -> Result<(), String> {
    let table = library.lang.source();
    save_manifest(|toml| {
        let toml = with_entry(toml, table, &library.name, &library.version);
        synchronize(library.lang, &declared(&toml, library.lang)?)?;
        // Without a version, the one that arrived.
        match installed_version(library).filter(|_| library.version == "*") {
            None => Ok(toml),
            Some(version) => {
                let toml = with_entry(&toml, table, &library.name, &version);
                let list: Vec<String> =
                    declared(&toml, library.lang)?.iter().map(Library::requested).collect();
                let _ = fs::write(folder(library.lang).join(ASKED_FILE), list.join("\n"));
                Ok(toml)
            }
        }
    })?;
    println!(
        "Biblioteca '{}' de {} agregada a umbrix.toml. Úsala con: usar {} \"...\" como nombre",
        library.name,
        library.lang.title(),
        if library.lang == Lang::Python { "python" } else { "js" }
    );
    Ok(())
}

/// The part of `umbrix install` about other languages.
pub fn install(toml: &str) -> Result<(), String> {
    for lang in [Lang::Python, Lang::Js] {
        if synchronize(lang, &declared(toml, lang)?)? {
            println!("Bibliotecas de {} instaladas", lang.title());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_versions_are_only_that() {
        let asked = |text: &str| Library::read(text).unwrap().map(|l| l.requested());
        assert_eq!(asked("python:numpy").unwrap(), "numpy");
        assert_eq!(asked("python:numpy@2.1.0").unwrap(), "numpy==2.1.0");
        assert_eq!(asked("python:discord.py@>=2,<3").unwrap(), "discord.py>=2,<3");
        assert_eq!(asked("node:lodash").unwrap(), "lodash@*");
        assert_eq!(asked("js:@babel/core@^7.1").unwrap(), "@babel/core@^7.1");
        assert!(Library::read("github:ana/util").is_none());
        for bad in [
            "python:", "python:-r x", "python:--index-url=http://x", "python:a b", "python:../x",
            "python:x@", "python:x@-e", "python:x;y", "node:@a", "node:a/b", "node:x@git+ssh://y",
            "node:x@$(y)", "python:x@http://y",
        ] {
            assert!(Library::read(bad).unwrap().is_err(), "{bad}");
        }
    }

    #[test]
    fn umbrix_toml_keeps_the_libraries_of_each_language() {
        let toml = with_entry("[project]\nname = \"a\"\n", "python", "discord.py", "2.3");
        let toml = with_entry(&toml, "node", "@babel/core", "^7");
        let toml = with_entry(&toml, "python", "numpy", "*");
        assert!(toml.contains("[python]\nnumpy = \"*\"\n\"discord.py\" = \"2.3\"\n"), "{toml}");
        assert!(toml.contains("[node]\n\"@babel/core\" = \"^7\"\n"), "{toml}");
        let toml = with_entry(&toml, "python", "discord.py", "2.4");
        let list: Vec<_> = declared(&toml, Lang::Python).unwrap().iter().map(Library::requested).collect();
        assert_eq!(list, ["numpy", "discord.py==2.4"]);
        assert!(declared("[python]\n--x = \"1\"\n", Lang::Python).is_err());
    }
}
