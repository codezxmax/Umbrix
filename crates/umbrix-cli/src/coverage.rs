//! Which statements of a project its tests run. Each test file runs in its own process, that
//! leaves its notes in a temporary file.

use crate::program::{self, load_and_check, shown_path};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{Program, StmtKind};
use umbrix_eval::modules::{parse_file, Project, PACKAGES_DIR};
use umbrix_eval::{native_crypto, Coverage};

/// `umbrix __cobertura notas.txt prueba.urx`. Only `umbrix test` uses it.
pub const COMMAND: &str = "__cobertura";

/// Line of a statement and times it ran.
type Statement = (usize, u64);

#[derive(Debug, Default)]
pub struct Report(BTreeMap<String, BTreeMap<usize, Statement>>);

/// Where the statements that do something start, with their lines. Declarations do not
/// count: importing the file already runs them.
pub fn statements(program: &Program) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    walk_stmts(
        &program.stmts,
        &mut |s| {
            let declares = matches!(
                s.kind,
                StmtKind::ActDecl { .. }
                    | StmtKind::ShapeDecl { .. }
                    | StmtKind::ContractDecl { .. }
                    | StmtKind::EnumDecl { .. }
                    | StmtKind::Use { .. }
            );
            if !declares {
                out.push((s.span.start, s.span.line));
            }
        },
        &mut |_| {},
    );
    out
}

pub fn temporary_file() -> PathBuf {
    let name = native_crypto::uuid_v4().unwrap_or_else(|_| std::process::id().to_string());
    std::env::temp_dir().join(format!("umbrix_cobertura_{}.txt", name))
}

/// Runs a test file and writes what it covered. Returns the exit code.
pub fn run(notes: &str, path: &str) -> i32 {
    let project = match load_and_check(path, false) {
        Ok(project) => project,
        Err(code) => return code,
    };
    let files = own_statements(&project);
    let notes = PathBuf::from(notes);
    program::run(path, &project, |interp| {
        interp.start_coverage();
        interp.before_exit(move |interp| write_notes(&notes, &files, &interp.take_coverage()));
    })
}

/// The files of the project, by the name that the interpreter gives them.
fn own_statements(project: &Project) -> Vec<(String, Vec<(usize, usize)>)> {
    let modules = project.modules.iter();
    let own = modules
        .filter(|m| !m.is_std && !m.path.iter().any(|p| p == PACKAGES_DIR))
        .map(|m| (m.file, &m.program));
    std::iter::once((0, &project.main))
        .chain(own)
        .filter_map(|(file, program)| {
            let (name, _) = project.sources.get(file)?;
            Some((name.to_string(), statements(program)))
        })
        .collect()
}

fn write_notes(notes: &Path, files: &[(String, Vec<(usize, usize)>)], seen: &Coverage) {
    let none = HashMap::new();
    let mut out = String::new();
    for (name, statements) in files {
        let times = seen.get(name).unwrap_or(&none);
        let shown = shown_path(name);
        for (start, line) in statements {
            let n = times.get(start).copied().unwrap_or(0);
            let _ = writeln!(out, "{}\t{}\t{}\t{}", start, line, n, shown);
        }
    }
    // Without the notes the file simply does not appear in the report.
    let _ = fs::write(notes, out);
}

impl Report {
    pub fn read_and_remove(notes: &Path) -> Self {
        let mut out = Self::default();
        for line in fs::read_to_string(notes).unwrap_or_default().lines() {
            let mut parts = line.splitn(4, '\t');
            let mut number = || parts.next()?.parse::<u64>().ok();
            if let (Some(start), Some(line), Some(n)) = (number(), number(), number()) {
                let file = parts.next().unwrap_or_default().to_string();
                let statements = out.0.entry(file).or_default();
                statements.insert(start as usize, (line as usize, n));
            }
        }
        let _ = fs::remove_file(notes);
        out
    }

    pub fn add(&mut self, other: Self) {
        for (file, statements) in other.0 {
            let mine = self.0.entry(file).or_default();
            for (start, (line, n)) in statements {
                mine.entry(start).or_insert((line, 0)).1 += n;
            }
        }
    }

    pub fn has(&self, file: &str) -> bool {
        self.0.contains_key(file)
    }

    pub fn add_unused(&mut self, file: &str, text: &str) {
        if let Ok(program) = parse_file(text, 0) {
            let all = statements(&program).into_iter();
            let all = all.map(|(start, line)| (start, (line, 0))).collect();
            self.0.insert(file.to_string(), all);
        }
    }

    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.0.retain(|file, _| keep(file));
    }

    pub fn show(&self) -> String {
        let files = || self.0.iter().filter(|(_, s)| !s.is_empty());
        if files().next().is_none() {
            return "\nCobertura: las pruebas no usan otros archivos del proyecto.\n".into();
        }
        let width = files().map(|(f, _)| f.chars().count()).max().unwrap_or(0);
        let mut out = String::from("\nCobertura:\n");
        let (mut all, mut all_run) = (0, 0);
        for (file, statements) in files() {
            let run = statements.values().filter(|(_, n)| *n > 0).count();
            all += statements.len();
            all_run += run;
            let mut missing: Vec<usize> = statements
                .values()
                .filter(|(_, n)| *n == 0)
                .map(|(line, _)| *line)
                .collect();
            missing.dedup();
            let note = match (run, missing.as_slice()) {
                (_, []) => String::new(),
                (0, _) => "ninguna prueba lo usa".into(),
                (_, lines) => format!("sin probar: {}", ranges(lines)),
            };
            let line = format!("  {:>4} %  {:<width$}  {}", percent(run, statements.len()), file, note);
            let _ = writeln!(out, "{}", line.trim_end());
        }
        let _ = writeln!(out, "  {:>4} %  en total", percent(all_run, all));
        out
    }
}

/// Never 100 when something is missing.
fn percent(run: usize, all: usize) -> usize {
    (run * 100).checked_div(all).unwrap_or(100)
}

/// `3, 7-9`
fn ranges(lines: &[usize]) -> String {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut lines = lines.to_vec();
    lines.sort_unstable();
    for line in lines {
        match out.last_mut() {
            Some((_, end)) if line <= *end + 1 => *end = line.max(*end),
            _ => out.push((line, line)),
        }
    }
    let show = |(a, b): &(usize, usize)| {
        if a == b {
            a.to_string()
        } else {
            format!("{}-{}", a, b)
        }
    };
    out.iter().map(show).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_lines_are_grouped() {
        assert_eq!(ranges(&[1, 2, 3, 7, 9, 10]), "1-3, 7, 9-10");
        assert_eq!(ranges(&[4, 4]), "4");
        assert_eq!(percent(199, 200), 99);
    }

    #[test]
    fn reports_of_several_tests_are_added() {
        let one = |n| {
            let statements = BTreeMap::from([(0, (1, n)), (9, (2, 0))]);
            Report(BTreeMap::from([("a.urx".to_string(), statements)]))
        };
        let mut sum = one(0);
        sum.add(one(3));
        assert!(sum.show().contains("50 %  a.urx  sin probar: 2"), "{}", sum.show());
    }
}
