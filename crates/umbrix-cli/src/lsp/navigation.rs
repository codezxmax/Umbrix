//! What a name is, where it is declared and where it is used.

use super::analysis::{header_of, is_name, Analysis, SourceFile, Target, Use};
use super::json;
use super::{docs, library, Answer, Server, Spot};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use umbrix_ast::natives::NATIVES;
use umbrix_ast::visit::uses_in;
use umbrix_eval::modules::PACKAGES_DIR;
use umbrix_eval::Value;
use umbrix_lexer::TokenKind;

/// Files looked at in the folder of a project.
const MAX_FILES: usize = 5000;

/// A place in some file, by its path.
pub type Place = (PathBuf, usize);

pub fn markdown(text: String) -> Value {
    json::object([
        ("kind", json::text("markdown")),
        ("value", json::text(text)),
    ])
}

pub fn code_block(code: &str) -> String {
    format!("```umbrix\n{}\n```", code)
}

impl Analysis {
    pub fn place(&self, target: Target) -> Option<Place> {
        Some((self.file(target.0)?.path.clone(), target.1))
    }

    /// The import whose path is at `offset`, and the file it leads to.
    fn import_at(&self, offset: usize) -> Option<(Range<usize>, String, Option<u32>)> {
        let text = self.main().source.as_str();
        uses_in(&self.project.main.stmts)
            .into_iter()
            .find_map(|(path, span)| {
                let written = text.get(span.start..span.end)?;
                let start = span.start + written.find('"')? + 1;
                let range = start..start + path.len();
                let here = (range.start..=range.end).contains(&offset);
                here.then(|| (range, path.clone(), self.project.imported(0, &path)))
            })
    }

    /// Explanation of a name that the runtime provides.
    fn native_help(&self, found: &Use) -> String {
        let tokens = self.main().tokens();
        let i = tokens.partition_point(|t| t.span.start < found.range.start);
        let module = match &tokens[..i.min(tokens.len())] {
            [.., owner, dot] if dot.kind == TokenKind::Dot => match &owner.kind {
                TokenKind::Ident(name) => name.as_str(),
                _ => "",
            },
            _ => "",
        };
        if let Some(n) = docs::native(module, &found.name) {
            let label = code_block(&docs::label(n, &found.name));
            return format!("{}\n\n{}", label, docs::meaning(n).unwrap_or_default());
        }
        code_block(&found.description)
    }
}

impl Server {
    pub fn hover(&mut self, spot: &Spot) -> Answer {
        let analysis = &spot.analysis;
        let source = &analysis.main().source;
        let answer = |range: Range<usize>, text: String| {
            json::object([
                ("contents", markdown(text)),
                ("range", source.write_range(range.start, range.end)),
            ])
        };
        if let Some((range, path, module)) = analysis.import_at(spot.offset) {
            let Some(file) = module.and_then(|m| analysis.file(m)) else {
                return Ok(Value::Void);
            };
            let summary = header_of(file.source.as_str()).unwrap_or_default();
            return Ok(answer(range, format!("**{}**\n\n{}", path, summary)));
        }
        let word = source.word_at(spot.offset);
        let Some(found) = analysis.use_at(spot.offset) else {
            return Ok(match word_help(analysis, &word) {
                Some(text) => answer(word, text),
                None => Value::Void,
            });
        };
        let Some(target) = found.target else {
            return Ok(answer(word, analysis.native_help(found)));
        };
        // The declaration knows the type that an action gives; its uses above may not.
        let declared = analysis.declaration_at(target);
        let description = match declared {
            Some(d) if found.description.is_empty() || found.description.starts_with("accion ") => {
                umbrix_eval::modules::plain_name(&d.description)
            }
            _ => found.description.clone(),
        };
        let mut text = code_block(&description);
        if let Some(comment) = analysis.comment_of(target) {
            text.push_str(&format!("\n\n{}", comment));
        }
        if let Some(file) = analysis.file(target.0).filter(|f| !f.is_std) {
            let line = file.source.line_of(target.1) + 1;
            let overview = crate::explicar::Overview::new(&analysis.project);
            if let Some(steps) = overview.brief(target.0, line) {
                text.push_str(&format!("\n\n**Qué hace**\n\n{}", steps));
            }
        }
        if let (true, Some(file)) = (target.0 != 0, analysis.file(target.0)) {
            text.push_str(&format!("\n\n*{}*", module_name(file)));
        }
        Ok(answer(word, text))
    }

    pub fn definition(&mut self, spot: &Spot) -> Answer {
        let analysis = &spot.analysis;
        if let Some((_, _, module)) = analysis.import_at(spot.offset) {
            let file = module.and_then(|m| analysis.file(m));
            return Ok(file.map_or(Value::Void, |f| self.location(f, 0..0)));
        }
        let Some(found) = analysis.use_at(spot.offset) else {
            return Ok(Value::Void);
        };
        let place = found
            .target
            .and_then(|(file, start)| Some((analysis.file(file)?, start)));
        Ok(match place {
            Some((file, start)) => self.location(file, start..start + found.name.len()),
            None => Value::Void,
        })
    }

    fn location(&self, file: &SourceFile, range: Range<usize>) -> Value {
        let path = if file.is_embedded {
            let copy = library::copy_to_disk(
                &format!("{}.urx", module_name(file)),
                file.source.as_str(),
            );
            match copy {
                Some(path) => path,
                None => return Value::Void,
            }
        } else {
            file.path.clone()
        };
        json::object([
            ("uri", json::text(self.uri_of(&path))),
            ("range", file.source.write_range(range.start, range.end)),
        ])
    }

    pub fn highlights(&mut self, spot: &Spot) -> Answer {
        let analysis = &spot.analysis;
        let source = &analysis.main().source;
        let Some(found) = analysis.use_at(spot.offset) else {
            return Ok(json::list([]));
        };
        let mut ranges: Vec<Range<usize>> = analysis
            .uses()
            .filter(|u| u.file == 0 && same_thing(u, found))
            .map(|u| u.range.clone())
            .collect();
        ranges.sort_by_key(|r| r.start);
        Ok(json::list(ranges.into_iter().map(|r| {
            json::object([("range", source.write_range(r.start, r.end))])
        })))
    }

    pub fn references(&mut self, spot: &Spot, declaration: bool) -> Answer {
        let analysis = &spot.analysis;
        let Some(found) = analysis.use_at(spot.offset) else {
            return Ok(json::list([]));
        };
        let Some(target) = found.target.and_then(|t| analysis.place(t)) else {
            let mut own: Vec<&Use> = analysis
                .uses()
                .filter(|u| u.file == 0 && same_thing(u, found))
                .collect();
            own.sort_by_key(|u| u.range.start);
            let main = analysis.main();
            return Ok(json::list(
                own.iter().map(|u| self.location(main, u.range.clone())),
            ));
        };
        let programs = self.programs_with(spot, &[&found.name]);
        let targets = same_methods(&programs, target);
        let mut seen: BTreeSet<Place> = BTreeSet::new();
        let mut out = Vec::new();
        for program in &programs {
            for u in program.uses() {
                let is_declaration = u.target == Some((u.file, u.range.start));
                let known = u.target.and_then(|t| program.place(t));
                if !known.is_some_and(|t| targets.contains(&t)) || (is_declaration && !declaration)
                {
                    continue;
                }
                let Some(file) = program.file(u.file) else {
                    continue;
                };
                if seen.insert((file.path.clone(), u.range.start)) {
                    let place = (file.path.clone(), u.range.start);
                    out.push((place, self.location(file, u.range.clone())));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(json::list(out.into_iter().map(|(_, location)| location)))
    }

    /// The programs of the project that mention any of these names. The first is the one
    /// of `spot`.
    pub fn programs_with(&self, spot: &Spot, names: &[&str]) -> Vec<Rc<Analysis>> {
        let own = &spot.analysis.main().path;
        let mut out = vec![Rc::clone(&spot.analysis)];
        for path in self.project_files(own) {
            if path == *own {
                continue;
            }
            let text = match self.unsaved(&path) {
                Some(text) => text,
                None => match std::fs::read_to_string(&path) {
                    Ok(text) => text,
                    Err(_) => continue,
                },
            };
            if names.iter().any(|n| text.contains(n)) {
                out.push(Rc::new(self.analyze(&path, &text)));
            }
        }
        out
    }

    /// Every `.urx` of the project that contains a file, without what was installed.
    fn project_files(&self, file: &Path) -> Vec<PathBuf> {
        let manifest = file.ancestors().skip(1).find(|d| d.join("umbrix.toml").is_file());
        let root = match (&self.root, manifest) {
            (Some(root), _) if file.starts_with(root) => root.as_path(),
            (_, Some(folder)) => folder,
            _ => super::folder_of(file),
        };
        let mut out = Vec::new();
        let mut pending = vec![(root.to_path_buf(), 0)];
        while let Some((folder, depth)) = pending.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let skipped = name.starts_with('.') || name == "target" || name == "node_modules";
                if kind.is_dir() && !skipped && depth < 16 {
                    pending.push((entry.path(), depth + 1));
                } else if kind.is_file() && name.ends_with(".urx") {
                    out.push(super::canonical(&entry.path()));
                }
                if out.len() >= MAX_FILES {
                    return out;
                }
            }
        }
        out.sort();
        out
    }
}

/// `std/math` or the name of the file.
pub fn module_name(file: &SourceFile) -> String {
    let parts: Vec<_> = file.path.with_extension("").iter().map(|p| p.to_owned()).collect();
    let from = if file.is_std { 2 } else { 1 };
    let last: Vec<_> = parts[parts.len().saturating_sub(from)..]
        .iter()
        .map(|p| p.to_string_lossy())
        .collect();
    last.join("/")
}

/// Whether a file came with the program or was downloaded, so it is not for editing.
pub fn is_foreign(file: &SourceFile) -> bool {
    let mut parts = file.path.iter();
    file.is_std
        || parts.any(|p| p == PACKAGES_DIR)
        || file.path.starts_with(super::canonical(&library::copies_folder()))
}

fn same_thing(a: &Use, b: &Use) -> bool {
    a.target == b.target && (a.target.is_some() || a.name == b.name)
}

/// The method itself, the one of the contract it fulfills and the ones of the other shapes
/// that also fulfill it.
pub fn same_methods(programs: &[Rc<Analysis>], first: Place) -> HashSet<Place> {
    let mut pairs = Vec::new();
    for program in programs {
        for (mine, asked) in &program.index.fulfills {
            let place = |at: umbrix_ast::Span| {
                // A method is a statement of its own: its name is the first one.
                let file = program.file(at.file)?;
                let tokens = file.tokens();
                let i = tokens.partition_point(|t| t.span.start < at.start);
                let name = tokens[i..]
                    .iter()
                    .take_while(|t| t.span.start < at.end)
                    .find(|t| matches!(t.kind, TokenKind::Ident(_)))?;
                Some((file.path.clone(), name.span.start))
            };
            if let (Some(a), Some(b)) = (place(*mine), place(*asked)) {
                pairs.push((a, b));
            }
        }
    }
    let mut out = HashSet::from([first]);
    loop {
        let before = out.len();
        for (a, b) in &pairs {
            if out.contains(a) || out.contains(b) {
                out.insert(a.clone());
                out.insert(b.clone());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Explanation of a word of the language or of a module of the runtime, if that is what is
/// written there.
fn word_help(analysis: &Analysis, range: &Range<usize>) -> Option<String> {
    let main = analysis.main();
    let written = main.source.as_str().get(range.clone())?;
    let tokens = main.tokens();
    let i = tokens.partition_point(|t| t.span.start < range.start);
    let token = tokens.get(i).filter(|t| t.span.start == range.start)?;
    let before = i.checked_sub(1).map(|i| &tokens[i].kind);
    let after = tokens.get(i + 1).map(|t| &t.kind);
    let is_field = matches!(before, Some(TokenKind::Dot | TokenKind::QuestionDot))
        || after == Some(&TokenKind::Colon);
    if is_name(token, written) && is_field {
        return None;
    }
    if after == Some(&TokenKind::Dot) {
        let members = NATIVES.iter().filter(|n| n.module == written);
        let members: Vec<&str> = members.map(|n| n.name).collect();
        return (!members.is_empty())
            .then(|| format!("Módulo `{}` de Umbrix: {}.", written, members.join(", ")));
    }
    let word = docs::word(written)?;
    Some(format!("{}\n\n{}", word.meaning, code_block(word.example)))
}
