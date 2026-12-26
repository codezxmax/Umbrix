//! `umbrix auditar`: finds the ways in which someone else could harm the people that use a
//! program, and says how to close each one.

mod checks;
mod fix;
mod flow;
mod html;
mod rules;
mod value;

use crate::packages;
use crate::program::{base_dir_of, find_programs, shown_path};
use rules::{Level, Rule};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use umbrix_ast::Span;
use umbrix_eval::modules::{Project, PACKAGES_DIR};

const USAGE: &str = "Uso: umbrix auditar [carpeta o archivo] [--json]";

/// Before a reason, in the line of a finding or in the one above:
/// `# auditar: acepto SEG-SQL porque la tabla está fija`
const ACCEPT: &str = "auditar: acepto ";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    file: String,
    line: usize,
    column: usize,
}

struct Finding {
    level: Level,
    rule: Rule,
    detail: String,
    at: Place,
    /// The line of code, and how much of it to underline.
    code: String,
    width: usize,
    way: Vec<(Place, String)>,
    /// The code that would go there, and the module that it needs.
    replacement: Option<(String, &'static str)>,
}

/// Runs the command and returns the exit code: 1 if there is something serious.
pub fn run(args: &[String]) -> i32 {
    let mut target = None;
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            other if other.starts_with('-') || target.is_some() => {
                eprintln!("No se entiende '{}'\n{}", other, USAGE);
                return 1;
            }
            other => target = Some(PathBuf::from(other)),
        }
    }
    let target = target.unwrap_or_else(|| PathBuf::from("."));
    let mut report = Report::default();
    if let Err(e) = report.read(&target) {
        eprintln!("{}", e);
        return 1;
    }
    if as_json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.show());
    }
    let is_serious = report.findings.iter().any(|f| f.level == Level::Serious);
    i32::from(is_serious || !report.unread.is_empty())
}

/// The same as text and as JSON, for another program.
pub fn look_into(target: &Path) -> Result<(String, String), String> {
    let mut report = Report::default();
    report.read(target)?;
    Ok((report.show(), report.to_json()))
}

/// The code and the reason of the comment that accepts something in a line, or above it.
fn accepted_at(at: &Place) -> Option<(String, String)> {
    let text = fs::read_to_string(&at.file).unwrap_or_default();
    let line = |n: usize| n.checked_sub(1).and_then(|i| text.lines().nth(i)).unwrap_or("");
    let above = line(at.line.saturating_sub(1)).trim();
    let (_, note) = [line(at.line), if above.starts_with('#') { above } else { "" }]
        .into_iter()
        .find_map(|l| l.split_once(ACCEPT))?;
    let (code, reason) = note.trim().split_once(' ').unwrap_or((note.trim(), ""));
    Some((code.to_string(), reason.to_string()))
}

fn is_reason(reason: &str) -> bool {
    reason.trim_start_matches("porque").trim().len() >= 8
}

#[derive(Default)]
struct Report {
    findings: Vec<Finding>,
    /// Files with mistakes, that could not be looked at.
    unread: Vec<(String, String)>,
    files: BTreeSet<String>,
    accepted: usize,
}

impl Report {
    fn read(&mut self, target: &Path) -> Result<(), String> {
        let mut files = Vec::new();
        if target.is_dir() {
            find_programs(target, &mut files);
        } else if target.is_file() {
            files.push(target.to_path_buf());
        } else {
            return Err(format!("No existe '{}'", target.display()));
        }
        if files.is_empty() {
            return Err(format!("No hay programas .urx en '{}'", target.display()));
        }
        let wanted: HashSet<PathBuf> = files.iter().filter_map(|f| f.canonicalize().ok()).collect();
        let mut projects = Vec::new();
        let mut imported: HashSet<PathBuf> = HashSet::new();
        for file in &files {
            let path = file.to_string_lossy().into_owned();
            let shown = shown_path(&path);
            let loaded = fs::read_to_string(file)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    Project::load(&path, &text, base_dir_of(&path)).map_err(|e| {
                        e.errors.iter().map(|d| e.sources.format(d)).collect::<String>()
                    })
                });
            match loaded {
                Ok(project) => {
                    imported.extend(project.modules.iter().filter_map(|m| m.path.canonicalize().ok()));
                    projects.push((file.canonicalize().unwrap_or_else(|_| file.clone()), project));
                }
                Err(e) => self.unread.push((shown.clone(), e)),
            }
            self.files.insert(shown);
        }
        let mut raw = BTreeMap::new();
        // What was looked at with a program that uses it.
        let mut seen: HashSet<PathBuf> = HashSet::new();
        // The program that uses a module already tells everything about it, and more. At the
        // end, two modules that import each other, and nobody else.
        let (alone, used): (Vec<_>, Vec<_>) = projects.iter().partition(|(path, _)| !imported.contains(path));
        for (path, project) in alone.into_iter().chain(used) {
            if seen.insert(path.clone()) {
                seen.extend(project.modules.iter().filter_map(|m| m.path.canonicalize().ok()));
                look_at(project, &wanted, &mut raw);
            }
        }
        for finding in raw.into_values() {
            self.keep(finding);
        }
        self.check_packages(target);
        self.findings.sort_by(|a, b| (a.level, &a.at).cmp(&(b.level, &b.at)));
        Ok(())
    }

    /// Unless the person accepted it, with a reason.
    fn keep(&mut self, mut finding: Finding) {
        // Also where the data passes through: it can end inside of a library.
        let is_accepted = |at: &Place| {
            accepted_at(at).is_some_and(|(code, reason)| code == finding.rule.code && is_reason(&reason))
        };
        if is_accepted(&finding.at) || finding.way.iter().any(|(at, _)| is_accepted(at)) {
            self.accepted += 1;
            return;
        }
        if let Some((code, _)) = accepted_at(&finding.at) {
            if code == finding.rule.code {
                finding.detail = format!("{} Se quiso aceptar, pero falta decir por qué.", finding.detail).trim().into();
            } else if !rules::codes().contains(&code.as_str()) {
                finding.detail = format!("{} El comentario acepta '{}', que no es un código.", finding.detail, code).trim().into();
            }
        }
        self.findings.push(finding);
    }

    fn check_packages(&mut self, target: &Path) {
        let start = if target.is_dir() { target } else { target.parent().unwrap_or(target) };
        let start = start.canonicalize().unwrap_or_default();
        let Some(root) = start.ancestors().find(|d| d.join("umbrix.toml").is_file()) else {
            return;
        };
        for (name, line) in packages::unlocked(root) {
            let file = shown_path(&root.join("umbrix.toml").to_string_lossy());
            let code = fs::read_to_string(root.join("umbrix.toml")).unwrap_or_default();
            self.findings.push(Finding {
                level: Level::Notice,
                rule: rules::PACKAGE,
                detail: format!("'{}' no está en umbrix.lock", name),
                at: Place { file, line, column: 1 },
                width: name.chars().count(),
                code: code.lines().nth(line - 1).unwrap_or_default().to_string(),
                way: Vec::new(),
                replacement: None,
            });
        }
    }

    // ---------- Showing ----------

    fn show(&self) -> String {
        let mut out = String::new();
        for (file, error) in &self.unread {
            out.push_str(&format!("No se pudo revisar {}:\n{}\n\n", file, error.trim_end()));
        }
        for f in &self.findings {
            let mark = if f.level == Level::Serious { "GRAVE" } else { "Aviso" };
            out.push_str(&format!("{}  {}  {}:{}:{}\n", mark, f.rule.code, f.at.file, f.at.line, f.at.column));
            out.push_str(&format!("  {}\n", f.rule.title));
            if !f.detail.is_empty() {
                out.push_str(&format!("  {}\n", f.detail));
            }
            out.push_str(&underlined(f));
            if f.way.len() > 1 {
                out.push_str("  El camino del dato:\n");
                for (at, what) in &f.way {
                    out.push_str(&format!("    {}:{}  {}\n", at.file, at.line, what));
                }
            }
            out.push_str(&format!("  Por qué importa: {}\n  Cómo se arregla: {}\n", f.rule.why, f.rule.fix));
            if let Some((code, module)) = &f.replacement {
                out.push_str(&format!("  En esta línea:   {}    # con: usar \"{}\"\n", code, module));
            }
            out.push('\n');
        }
        let serious = self.findings.iter().filter(|f| f.level == Level::Serious).count();
        let notices = self.findings.len() - serious;
        let accepted = match self.accepted {
            0 => String::new(),
            n => format!(", {} aceptado(s) en el código", n),
        };
        out.push_str(&format!(
            "{} archivo(s) revisados: {} grave(s), {} aviso(s){}\n",
            self.files.len(),
            serious,
            notices,
            accepted
        ));
        if !self.findings.is_empty() {
            out.push_str("Si uno no aplica, escribe encima de la línea: # auditar: acepto CÓDIGO porque ...\n");
        }
        out
    }

    fn to_json(&self) -> String {
        let place = |p: &Place| format!("\"archivo\":{},\"linea\":{},\"columna\":{}", quote(&p.file), p.line, p.column);
        let findings: Vec<String> = self
            .findings
            .iter()
            .map(|f| {
                let way: Vec<String> = f.way.iter().map(|(p, what)| format!("{{{},\"que\":{}}}", place(p), quote(what))).collect();
                format!(
                    "{{\"codigo\":{},\"nivel\":{},{},\"titulo\":{},\"detalle\":{},\"porque\":{},\"arreglo\":{},\"reemplazo\":{},\"camino\":[{}]}}",
                    quote(f.rule.code),
                    quote(if f.level == Level::Serious { "grave" } else { "aviso" }),
                    place(&f.at),
                    quote(f.rule.title),
                    quote(&f.detail),
                    quote(f.rule.why),
                    quote(f.rule.fix),
                    f.replacement.as_ref().map_or("null".into(), |(code, _)| quote(code)),
                    way.join(",")
                )
            })
            .collect();
        let unread: Vec<String> = self
            .unread
            .iter()
            .map(|(file, e)| format!("{{\"archivo\":{},\"error\":{}}}", quote(file), quote(e.trim_end())))
            .collect();
        format!(
            "{{\"version\":1,\"archivos\":{},\"aceptados\":{},\"sin_revisar\":[{}],\"hallazgos\":[{}]}}",
            self.files.len(),
            self.accepted,
            unread.join(","),
            findings.join(",")
        )
    }
}

fn quote(text: &str) -> String {
    let value = umbrix_eval::Value::text(text);
    umbrix_eval::stdlib::to_json(&value, Span::default()).unwrap_or_else(|_| "\"\"".into())
}

/// The line of code with the place marked under it.
fn underlined(f: &Finding) -> String {
    let code = f.code.trim_end();
    let indent = code.chars().take_while(|c| c.is_whitespace()).count();
    let shown: String = code.trim_start().chars().take(110).collect();
    let before = (f.at.column - 1).saturating_sub(indent).min(shown.chars().count());
    let width = f.width.clamp(1, (shown.chars().count() - before).max(1));
    let number = f.at.line.to_string();
    format!(
        "    {} | {}\n    {} | {}{}\n",
        number,
        shown,
        " ".repeat(number.len()),
        " ".repeat(before),
        "^".repeat(width)
    )
}

/// Finds everything in a program and its modules, once for each place.
fn look_at(project: &Project, wanted: &HashSet<PathBuf>, out: &mut BTreeMap<(Place, &'static str), Finding>) {
    let is_own = |file: u32| {
        file == 0
            || project.modules.iter().any(|m| {
                m.file == file
                    && !m.is_embedded
                    && !m.path.iter().any(|p| p == PACKAGES_DIR)
                    && m.path.canonicalize().is_ok_and(|p| wanted.contains(&p))
            })
    };
    let place = |at: Span| {
        let file = project.sources.get(at.file).map_or("", |(name, _)| name);
        Place { file: shown_path(file), line: at.line, column: at.col }
    };
    let code = |at: Span| {
        let text = project.sources.get(at.file).map_or("", |(_, text)| text);
        let line = text.lines().nth(at.line.saturating_sub(1)).unwrap_or_default().to_string();
        let width = text.get(at.start..at.end).unwrap_or("").lines().next().map_or(1, |l| l.chars().count());
        (line, width)
    };
    let mut add = |rule: Rule, level: Level, at: Span, detail: String, way: Vec<(Place, String)>, replacement| {
        let (line, width) = code(at);
        let place = place(at);
        let key = (place.clone(), rule.code);
        let new = Finding { level, rule, detail, at: place, code: line, width, way, replacement };
        match out.get(&key) {
            // The most serious one, told in the shortest way.
            Some(old) if (old.level, old.way.len()) <= (new.level, new.way.len()) => {}
            _ => {
                out.insert(key, new);
            }
        }
    };
    let program = project.flatten();
    let is_std = |file: u32| {
        // The file audited may be one of the library itself.
        let in_library = || Path::new(&project.sources.get(file).map_or("", |(name, _)| name).replace('\\', "/"))
            .parent()
            .is_some_and(|folder| folder.ends_with("std"));
        let module = project.modules.iter().find(|m| m.file == file);
        module.map_or_else(in_library, |m| m.is_std)
    };
    for hit in flow::follow(&program, &is_own, &is_std) {
        let value::Root::Source(source) = hit.origin.root else {
            continue;
        };
        let Some(level) = hit.danger.level(source) else {
            continue;
        };
        let way = hit.origin.steps.iter().filter(|s| s.at.line > 0 && is_own(s.at.file));
        let mut way: Vec<(Place, String)> = way.map(|s| (place(s.at), s.what.clone())).collect();
        way.dedup();
        let detail = hit.origin.note.map(|n| format!("Aunque pase por web.escape(), {}.", n)).unwrap_or_default();
        let source = project.sources.get(hit.at.file).map_or("", |(_, text)| text);
        let replacement = fix::exact(&program, source, hit.danger, hit.at);
        add(hit.danger.rule(), level, hit.at, detail, way, replacement);
    }
    for seen in checks::look(&program, &is_own) {
        add(seen.rule, seen.level, seen.at, seen.detail, Vec::new(), None);
    }
}
