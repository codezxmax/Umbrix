//! What is known about a file and the ones it imports: which name is where and what it
//! refers to. Everything is measured in bytes of the text of each file.

use super::text::Source;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{Diagnostic, Expr, ExprKind, MatchPattern, Program, Span, Stmt, StmtKind};
use umbrix_eval::modules::{plain_name, Draft, Meaning, OpenFiles, Project};
use umbrix_lexer::{Lexer, TemplatePiece, Token, TokenKind};
use umbrix_typecheck::{Declaration, Index, Kind, TypeChecker};

pub struct SourceFile {
    pub path: PathBuf,
    pub source: Source,
    /// Part of the standard library.
    pub is_std: bool,
    /// Comes inside this program, so there is no such file on the disk.
    pub is_embedded: bool,
    tokens: OnceCell<Vec<Token>>,
}

impl SourceFile {
    /// The code without its texts, but with what they have between braces.
    pub fn tokens(&self) -> &[Token] {
        self.tokens.get_or_init(|| code_tokens(self.source.as_str()))
    }
}

/// A declaration: the number of its file and where its name starts.
pub type Target = (u32, usize);

/// File, start and name of a declaration as the checker tells it.
type Declared = (u32, usize, String);

/// A name in the code and what it means.
#[derive(Debug, Clone)]
pub struct Use {
    pub file: u32,
    pub range: Range<usize>,
    pub name: String,
    pub description: String,
    /// Nothing for what the runtime provides.
    pub target: Option<Target>,
}

/// `usar "std/csv" como csv`
pub struct Alias {
    pub file: u32,
    pub name: String,
    pub path: String,
    pub range: Range<usize>,
}

pub struct Analysis {
    pub project: Project,
    pub files: Vec<SourceFile>,
    pub index: Index,
    /// The same errors that `umbrix check` shows, and the strict warnings.
    pub errors: Vec<Diagnostic>,
    /// Whether the text could be read whole.
    pub complete: bool,
    /// By file and position.
    uses: HashMap<Target, Use>,
    aliases: Vec<Alias>,
    /// Names already found by `name_place`.
    places: RefCell<HashMap<Declared, Option<Range<usize>>>>,
}

impl Analysis {
    pub fn new(path: &Path, text: &str, base_dir: &Path, open: OpenFiles) -> Self {
        let name = path.display().to_string();
        let Draft {
            project,
            errors,
            is_complete: complete,
        } = Project::load_anyway(&name, text, base_dir, open);
        let modules: Vec<(&Program, bool)> = project
            .modules
            .iter()
            .map(|m| (&m.program, !m.is_std))
            .collect();
        let (checked, index) = TypeChecker::inspect_project(&project.main, &modules, true);
        let mut errors = match checked {
            Err(found) if errors.is_empty() => found,
            _ => errors,
        };
        umbrix_eval::foreign::advise(&mut errors, &project.sources);
        let mut files = Vec::new();
        while let Some((name, text)) = project.sources.get(files.len() as u32) {
            let module = project
                .modules
                .iter()
                .find(|m| m.file as usize == files.len());
            files.push(SourceFile {
                path: PathBuf::from(name),
                source: Source::new(text.to_string()),
                is_std: module.is_some_and(|m| m.is_std),
                is_embedded: module.is_some_and(|m| m.is_embedded),
                tokens: OnceCell::new(),
            });
        }
        let mut analysis = Self {
            project,
            files,
            index,
            errors,
            complete,
            uses: HashMap::new(),
            aliases: Vec::new(),
            places: RefCell::default(),
        };
        analysis.aliases = analysis.find_aliases();
        analysis.uses = analysis.find_uses();
        analysis
    }

    pub fn main(&self) -> &SourceFile {
        &self.files[0]
    }

    pub fn file(&self, number: u32) -> Option<&SourceFile> {
        self.files.get(number as usize)
    }

    pub fn uses(&self) -> impl Iterator<Item = &Use> {
        self.uses.values()
    }

    /// The name that includes a byte of the main file, or ends there.
    pub fn use_at(&self, offset: usize) -> Option<&Use> {
        let word = self.main().source.word_at(offset);
        self.uses.get(&(0, word.start))
    }

    /// Programs of the user among the loaded files, with their numbers.
    pub fn programs(&self) -> impl Iterator<Item = (u32, &Program)> {
        let own = self.project.modules.iter().filter(|m| !m.is_std);
        std::iter::once((0, &self.project.main)).chain(own.map(|m| (m.file, &m.program)))
    }

    pub fn declaration_at(&self, target: Target) -> Option<&Declaration> {
        let all = self.index.globals.iter().chain(&self.index.types);
        all.chain(self.index.declarations.iter().rev())
            .filter(|d| d.at.file == target.0)
            .find(|d| self.target_of(d.at, &d.name) == Some(target))
    }

    /// What a name written at the top of a file means.
    pub fn meaning(&self, file: u32, name: &str) -> Option<&Meaning> {
        self.project.names.visible.get(&file)?.get(name)
    }

    /// The names that a module offers, with what they are.
    pub fn exports(&self, module: u32) -> Vec<&Declaration> {
        let Some(names) = self.project.names.exports.get(&module) else {
            return Vec::new();
        };
        let public = names
            .iter()
            .filter(|(n, _)| !umbrix_eval::modules::is_private(n));
        public.filter_map(|(_, last)| self.global(last)).collect()
    }

    /// A variable, action or type by the name it has in the whole program.
    pub fn global(&self, last: &str) -> Option<&Declaration> {
        let all = self.index.types.iter().chain(&self.index.globals);
        all.into_iter().find(|d| d.name == last)
    }

    pub fn kind_of(&self, target: Target) -> Option<Kind> {
        self.declaration_at(target).map(|d| d.kind)
    }

    /// Where exactly the name declared at `at` is written.
    pub fn target_of(&self, at: Span, name: &str) -> Option<Target> {
        self.name_place(at, &plain_name(name))
            .map(|r| (at.file, r.start))
    }

    fn name_place(&self, at: Span, name: &str) -> Option<Range<usize>> {
        let key = (at.file, at.start, name.to_string());
        if let Some(known) = self.places.borrow().get(&key) {
            return known.clone();
        }
        let found = self.file(at.file).and_then(|f| {
            let tokens = f.tokens();
            let from = tokens.partition_point(|t| t.span.start < at.start);
            tokens[from..]
                .iter()
                .take_while(|t| t.span.start < at.end)
                .find(|t| is_name(t, name))
                .map(|t| t.span.start..t.span.end)
        });
        self.places.borrow_mut().insert(key, found.clone());
        found
    }

    fn find_aliases(&self) -> Vec<Alias> {
        let mut out = Vec::new();
        for (file, program) in self.programs() {
            walk_stmts(
                &program.stmts,
                &mut |s| {
                    let StmtKind::Use {
                        path,
                        alias: Some(name),
                    } = &s.kind
                    else {
                        return;
                    };
                    if let Some(range) = self.name_place(s.span, name) {
                        out.push(Alias {
                            file,
                            name: name.clone(),
                            path: path.clone(),
                            range,
                        });
                    }
                },
                &mut |_| {},
            );
        }
        out
    }

    fn find_uses(&self) -> HashMap<Target, Use> {
        let mut uses: HashMap<Target, Use> = HashMap::new();
        let mut add = |mut found: Use| {
            found.name = plain_name(&found.name);
            found.description = plain_name(&found.description);
            // `csv.leer` is a single name for the checker.
            found.range.start = found.range.end.saturating_sub(found.name.len());
            // The name must be there as written: what the parser makes up is not.
            let written = self
                .file(found.file)
                .and_then(|f| f.source.as_str().get(found.range.clone()));
            if written == Some(found.name.as_str()) {
                uses.entry((found.file, found.range.start)).or_insert(found);
            }
        };
        for r in &self.index.references {
            add(Use {
                file: r.span.file,
                range: r.span.start..r.span.end,
                name: r.name.clone(),
                description: r.description.clone(),
                target: r.declared.and_then(|at| self.target_of(at, &r.name)),
            });
        }
        // Actions are noted twice: the last time with the type they give.
        for d in self.index.globals.iter().chain(self.index.declarations.iter().rev()) {
            if self.file(d.at.file).is_none_or(|f| f.is_std) {
                continue;
            }
            if let Some(range) = self.name_place(d.at, &plain_name(&d.name)) {
                add(Use {
                    file: d.at.file,
                    name: d.name.clone(),
                    description: d.description.clone(),
                    target: Some((d.at.file, range.start)),
                    range,
                });
            }
        }
        for key in &self.index.keys {
            let Some(file) = self.file(key.span.file) else {
                continue;
            };
            let tokens = file.tokens();
            let value = tokens.partition_point(|t| t.span.start < key.span.start);
            if let [.., name, colon] = &tokens[..value] {
                if colon.kind == TokenKind::Colon && is_name(name, &key.name) {
                    add(Use {
                        file: key.span.file,
                        range: name.span.start..name.span.end,
                        name: key.name.clone(),
                        description: key.description.clone(),
                        target: key.declared.and_then(|at| self.target_of(at, &key.name)),
                    });
                }
            }
        }
        for alias in &self.aliases {
            add(Use {
                file: alias.file,
                range: alias.range.clone(),
                name: alias.name.clone(),
                description: describe_alias(alias),
                target: Some((alias.file, alias.range.start)),
            });
        }
        // The checker does not tell where types and the names of modules are written.
        for (number, _) in self.programs() {
            let tokens = self.file(number).map_or(&[][..], SourceFile::tokens);
            for (i, tok) in tokens.iter().enumerate() {
                let TokenKind::Ident(name) = &tok.kind else {
                    continue;
                };
                let before = i.checked_sub(1).map(|i| &tokens[i].kind);
                let is_key = matches!(before, Some(TokenKind::LBrace | TokenKind::Comma))
                    && tokens.get(i + 1).map(|t| &t.kind) == Some(&TokenKind::Colon);
                if is_key || matches!(before, Some(TokenKind::Dot | TokenKind::QuestionDot)) {
                    continue;
                }
                let mut note = |tok: &Token, d: &Declaration| {
                    add(Use {
                        file: number,
                        range: tok.span.start..tok.span.end,
                        name: d.name.clone(),
                        description: d.description.clone(),
                        target: self.target_of(d.at, &d.name),
                    })
                };
                match self.meaning(number, name) {
                    Some(Meaning::Global(last)) => {
                        if let Some(ty) = self.index.types.iter().find(|t| t.name == *last) {
                            note(tok, ty);
                        }
                    }
                    Some(Meaning::Module(module)) => {
                        let [dot, member, ..] = &tokens[i + 1..] else {
                            continue;
                        };
                        if dot.kind != TokenKind::Dot {
                            continue;
                        }
                        let exports = self.project.names.exports.get(module);
                        let TokenKind::Ident(field) = &member.kind else {
                            continue;
                        };
                        let last = exports.and_then(|e| e.get(field));
                        if let Some(d) = last.and_then(|last| self.global(last)) {
                            note(member, d);
                        }
                        let mut aliases = self.aliases.iter();
                        if let Some(a) = aliases.find(|a| a.file == number && a.name == *name) {
                            add(Use {
                                file: number,
                                range: tok.span.start..tok.span.end,
                                name: name.clone(),
                                description: describe_alias(a),
                                target: Some((number, a.range.start)),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        uses
    }

    /// The comment right above a declaration.
    pub fn comment_of(&self, target: Target) -> Option<String> {
        let file = self.file(target.0)?;
        comment_above(&file.source, target.1)
    }
}

fn describe_alias(alias: &Alias) -> String {
    format!("usar \"{}\" como {}", alias.path, alias.name)
}

pub fn is_name(token: &Token, name: &str) -> bool {
    matches!(&token.kind, TokenKind::Ident(n) if n == name)
}

/// The `# ...` lines right before the one of `offset`, without their marks.
pub fn comment_above(source: &Source, offset: usize) -> Option<String> {
    let mut lines = Vec::new();
    for number in (0..source.line_of(offset)).rev() {
        let line = source.line(number).trim();
        match line.strip_prefix('#') {
            // Not the end of a block comment, nor a separator.
            Some(rest) if !rest.starts_with("##") => {
                lines.push(rest.trim().trim_matches('-').trim())
            }
            _ => break,
        }
    }
    lines.reverse();
    let text = lines.join("\n").trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The block comment at the start of a file.
pub fn header_of(source: &str) -> Option<String> {
    let rest = source.trim_start_matches('\u{feff}').trim_start();
    let body = rest.strip_prefix("###")?.split("###").next()?;
    let lines: Vec<&str> = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Tokens of the code, also of the one written inside texts, in order.
pub fn code_tokens(source: &str) -> Vec<Token> {
    let mut out = Vec::new();
    collect_tokens(source, 0, 0, 0, &mut out);
    if let Some(end) = out.last().map(|t: &Token| t.span.end) {
        out.push(Token::new(TokenKind::Eof, Span::new(end, end, 0, 0)));
    }
    out
}

fn collect_tokens(source: &str, base: usize, line: usize, depth: usize, out: &mut Vec<Token>) {
    for mut tok in Lexer::tokenize_anyway(source).0 {
        if tok.kind == TokenKind::Eof {
            continue;
        }
        if let TokenKind::TemplateText(pieces) = &tok.kind {
            for piece in pieces {
                if let (TemplatePiece::Expr { code, at: Some(at), .. }, true) = (piece, depth < 20) {
                    collect_tokens(code, base + at.start, line + at.line - 1, depth + 1, out);
                }
            }
            continue;
        }
        tok.span.start += base;
        tok.span.end += base;
        tok.span.line += line;
        out.push(tok);
    }
}

/// Every pattern under the statements.
fn walk_patterns<'a>(stmts: &'a [Stmt], on_pattern: &mut dyn FnMut(&'a MatchPattern)) {
    let mut found: Vec<&'a MatchPattern> = Vec::new();
    let mut exprs: Vec<&'a Expr> = Vec::new();
    walk_stmts(
        stmts,
        &mut |s| {
            if let StmtKind::Match { arms, .. } = &s.kind {
                found.extend(arms.iter().map(|a| &a.pattern));
            }
        },
        &mut |e| exprs.push(e),
    );
    for e in exprs {
        if let ExprKind::Match { arms, .. } = &e.kind {
            found.extend(arms.iter().map(|a| &a.pattern));
        }
    }
    while let Some(pattern) = found.pop() {
        on_pattern(pattern);
        match pattern {
            MatchPattern::Variant { args, .. } | MatchPattern::Any(args) => found.extend(args),
            MatchPattern::List { items, .. } => found.extend(items),
            MatchPattern::Map { fields, .. } => found.extend(fields.iter().map(|(_, p)| p)),
            _ => {}
        }
    }
}

/// Names that also are the key of a map, because it was left out: `{ nombre, edad }`.
pub struct Shorthands {
    /// Renaming them needs the key: `{ nombre: otro }`.
    pub keyed: HashSet<usize>,
    /// `fijo { nombre } = mapa` has no way to give the variable another name.
    pub fixed: HashSet<usize>,
}

impl Analysis {
    pub fn shorthands(&self, number: u32) -> Shorthands {
        let mut out = Shorthands {
            keyed: HashSet::new(),
            fixed: HashSet::new(),
        };
        let (Some(file), Some((_, program))) = (
            self.file(number),
            self.programs().find(|(n, _)| *n == number),
        ) else {
            return out;
        };
        let tokens = file.tokens();
        let has_key = |start: usize| {
            let i = tokens.partition_point(|t| t.span.start < start);
            i > 0 && tokens[i - 1].kind == TokenKind::Colon
        };
        let keyed = RefCell::new(&mut out.keyed);
        let fixed = &mut out.fixed;
        walk_stmts(
            &program.stmts,
            &mut |s| {
                if let StmtKind::DestructureMap { names, .. } = &s.kind {
                    fixed.extend(
                        names
                            .iter()
                            .filter_map(|n| self.target_of(s.span, n).map(|(_, start)| start)),
                    );
                }
            },
            &mut |e| {
                let ExprKind::Map(entries) = &e.kind else {
                    return;
                };
                for (key, value) in entries {
                    let same = matches!(&value.kind, ExprKind::Ident(n) if n == key);
                    if same && !has_key(value.span.start) {
                        keyed.borrow_mut().insert(value.span.start);
                    }
                }
            },
        );
        walk_patterns(&program.stmts, &mut |p| {
            let MatchPattern::Map { fields, .. } = p else {
                return;
            };
            for (key, value) in fields {
                if let MatchPattern::Bind { name, span } = value {
                    if name == key && !has_key(span.start) {
                        keyed.borrow_mut().insert(span.start);
                    }
                }
            }
        });
        out
    }
}
