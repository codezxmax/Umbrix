//! What a program does, told in Spanish: what it is for, what happens when it runs, each
//! action step by step, what it touches outside and who calls whom.

use super::phrases::{callee_of, contracted, listed, native_name, type_phrase, Callee, Narrator, Step};
use crate::doc;
use crate::program::shown_path;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{Expr, ExprKind, FieldDef, Param, Program, Stmt, StmtKind, Type};
use umbrix_eval::modules::{plain_name, Project};

/// Something with steps: an action, or what a file does when it is loaded.
pub struct Action<'a> {
    /// Its last name, which is only of it.
    pub id: String,
    /// `saludar` or `Tarea.marcar`.
    pub label: String,
    pub file: u32,
    pub line: usize,
    params: &'a [Param],
    returns: Option<&'a Type>,
    body: Vec<&'a Stmt>,
}

/// The files of the person, their actions and who calls whom.
pub struct Overview<'a> {
    project: &'a Project,
    pub actions: Vec<Action<'a>>,
    /// By the position of the action: the ones it calls or hands over, in order.
    pub calls: Vec<Vec<usize>>,
    /// By the position of the action: the modules of the library it uses directly.
    pub uses: Vec<BTreeSet<String>>,
}

/// What the program does outside of itself.
const EFFECTS: &[(&str, &[&str])] = &[
    ("Pregunta a la persona", &["input"]),
    ("Lee archivos", &["fs.read", "fs.read_bytes", "fs.list", "fs.walk", "fs.stat", "fs.exists", "crypto.sha256_file", "web.file"]),
    ("Escribe archivos", &["fs.write", "fs.append", "fs.replace", "fs.write_bytes", "fs.mkdir", "fs.copy", "fs.rename"]),
    ("Borra archivos o carpetas", &["fs.remove", "fs.remove_dir"]),
    ("Usa una base de datos SQLite", &["sqlite.exec", "sqlite.query", "sqlite.transaction"]),
    ("Se conecta a otras direcciones", &["http.get", "http.post", "http.put", "http.patch", "http.delete", "http.request", "http.stream"]),
    ("Atiende peticiones web", &["web.serve", "http.serve"]),
    ("Ejecuta otros programas", &["os.run", "os.launch_window", "puente"]),
    ("Lee variables de entorno", &["os.env"]),
    ("Dibuja en una página", &["lienzo.abrir"]),
    ("Muestra notificaciones", &["os.notify"]),
];

fn effect_of(native: &str) -> Option<usize> {
    EFFECTS.iter().position(|(_, names)| names.contains(&native))
}

impl<'a> Overview<'a> {
    pub fn new(project: &'a Project) -> Self {
        let mut files: Vec<(u32, &Program)> = vec![(0, &project.main)];
        files.extend(project.modules.iter().filter(|m| !m.is_std).map(|m| (m.file, &m.program)));
        let mut actions = Vec::new();
        for (file, program) in &files {
            let loose = program.stmts.iter().filter(|s| {
                !matches!(
                    s.kind,
                    StmtKind::ActDecl { .. }
                        | StmtKind::ShapeDecl { .. }
                        | StmtKind::ContractDecl { .. }
                        | StmtKind::EnumDecl { .. }
                        | StmtKind::Use { .. }
                )
            });
            actions.push(Action {
                id: format!("<{file}>"),
                label: if *file == 0 { "programa".into() } else { module_label(project, *file) },
                file: *file,
                line: 1,
                params: &[],
                returns: None,
                body: loose.collect(),
            });
            collect(&program.stmts, *file, &mut actions);
        }
        let mut out = Self {
            project,
            actions,
            calls: Vec::new(),
            uses: Vec::new(),
        };
        out.link();
        out
    }

    fn link(&mut self) {
        let library: HashMap<&str, String> = self
            .project
            .modules
            .iter()
            .filter(|m| m.is_std)
            .flat_map(|m| {
                let path = library_path(&m.path.to_string_lossy());
                m.program.stmts.iter().filter_map(move |s| match &s.kind {
                    StmtKind::ActDecl { name, .. } | StmtKind::ShapeDecl { name, .. } => {
                        Some((name.as_str(), path.clone()))
                    }
                    _ => None,
                })
            })
            .collect();
        for action in &self.actions {
            let mut calls: Vec<usize> = Vec::new();
            let mut uses = BTreeSet::new();
            let owner = action.label.split_once('.').map(|(shape, _)| shape);
            for_each_expr(&action.body, &mut |e| {
                let mut found: Vec<usize> = Vec::new();
                match &e.kind {
                    ExprKind::Ident(name) => {
                        found.extend(self.actions.iter().position(|a| a.id == *name));
                        uses.extend(library.get(name.as_str()).cloned());
                    }
                    ExprKind::ShapeInit { name, .. } => uses.extend(library.get(name.as_str()).cloned()),
                    ExprKind::Call { callee, .. } => {
                        if let Callee::Method(object, name) = callee_of(callee) {
                            let is_self = matches!(&object.kind, ExprKind::Ident(n) if n == "self");
                            let ending = format!(".{}", name);
                            for (i, a) in self.actions.iter().enumerate() {
                                let is_there = a.label.ends_with(&ending);
                                let is_own = owner.is_some_and(|o| a.label == format!("{o}{ending}"));
                                if is_there && (!is_self || is_own) {
                                    found.push(i);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                for i in found {
                    if !calls.contains(&i) {
                        calls.push(i);
                    }
                }
            });
            self.calls.push(calls);
            self.uses.push(uses);
        }
    }

    fn narrator(&self) -> Narrator<'_> {
        let library = self.project.modules.iter().filter(|m| m.is_std);
        let names = library.flat_map(|m| &m.program.stmts).filter_map(|s| match &s.kind {
            StmtKind::ActDecl { name, .. } => Some(name.as_str()),
            _ => None,
        });
        Narrator {
            sources: &self.project.sources,
            library: names.collect(),
        }
    }

    pub fn file_label(&self, file: u32) -> String {
        module_label(self.project, file)
    }

    fn text_of(&self, file: u32) -> &str {
        self.project.sources.get(file).map_or("", |(_, text)| text)
    }

    /// Everything about the program, as text with Markdown marks.
    pub fn show(&self, name: &str) -> String {
        let mut out = format!("# {}\n", name);
        let about = summary(self.text_of(0));
        if !about.is_empty() {
            out.push_str(&format!("\n{}\n", about));
        }
        let main = &self.actions[0];
        if !main.body.is_empty() {
            out.push_str("\n## Qué pasa al ejecutarlo\n\n");
            out.push_str(&self.show_steps(main));
        }
        let own: Vec<&Action> = self.actions[1..].iter().filter(|a| a.file == 0).collect();
        if !own.is_empty() {
            out.push_str("\n## Sus acciones\n");
            for action in &own {
                out.push_str(&format!("\n{}", self.show_action(action, "### ")));
            }
        }
        let types = self.show_types();
        if !types.is_empty() {
            out.push_str(&format!("\n## Sus tipos\n\n{}", types));
        }
        let used = self.show_modules();
        if !used.is_empty() {
            out.push_str(&format!("\n## Qué usa\n\n{}", used));
        }
        out.push_str(&format!("\n## Qué toca fuera del programa\n\n{}", self.show_effects()));
        if self.calls.iter().any(|c| !c.is_empty()) {
            out.push_str(&format!("\n## Quién llama a quién\n\n```text\n{}```\n", self.show_tree()));
        }
        out
    }

    fn show_steps(&self, action: &Action) -> String {
        let mut steps = self.steps_of(action);
        // The comment of the file was already told.
        if let Some(first) = steps.first_mut().filter(|_| action.id == "<0>") {
            if summary(self.text_of(0)).contains(&first.note) {
                first.note.clear();
            }
        }
        let mut out = String::new();
        for (i, step) in steps.iter().enumerate() {
            write_step(step, &format!("{}. ", i + 1), 0, &mut out);
        }
        contracted(&out)
    }

    fn steps_of(&self, action: &Action) -> Vec<Step> {
        let narrator = self.narrator();
        let body: Vec<Stmt> = action.body.iter().map(|s| (*s).clone()).collect();
        narrator.steps(&body)
    }

    /// Its signature in words, its comment and its steps.
    pub fn show_action(&self, action: &Action, mark: &str) -> String {
        let names: Vec<&str> = action.params.iter().map(|p| p.name.as_str()).filter(|n| *n != "self").collect();
        let mut out = format!("{}`{}({})` (línea {})\n\n", mark, action.label, names.join(", "), action.line);
        let comment = doc::comment_above(self.text_of(action.file), action.line);
        // The first one of a file may be right under the comment of the file.
        if !comment.is_empty() && !summary(self.text_of(action.file)).contains(&comment) {
            out.push_str(&format!("{}\n\n", comment));
        }
        out.push_str(&format!("{}\n\n", self.signature(action)));
        out.push_str(&self.show_steps(action));
        out
    }

    fn signature(&self, action: &Action) -> String {
        let narrator = self.narrator();
        let received: Vec<String> = action
            .params
            .iter()
            .filter(|p| p.name != "self")
            .map(|p| {
                let mut about: Vec<String> = Vec::new();
                about.extend(p.ty.as_ref().map(type_phrase));
                about.extend(p.default.as_ref().map(|d| format!("si se omite, {}", narrator.value(d))));
                match about.as_slice() {
                    [] => format!("`{}`", p.name),
                    some => format!("`{}` ({})", p.name, some.join("; ")),
                }
            })
            .collect();
        let gives = match action.returns {
            Some(Type::Void) => None,
            Some(ty) => Some(format!("da {}", type_phrase(ty))),
            None if gives_something(&action.body) => Some("da un resultado".into()),
            None => None,
        };
        match (received.as_slice(), gives) {
            ([], None) => "No recibe ni da nada.".into(),
            ([], Some(gives)) => format!("No recibe nada y {}.", gives),
            (some, None) => format!("Recibe {}.", listed(some)),
            (some, Some(gives)) => format!("Recibe {}, y {}.", listed(some), gives),
        }
    }

    /// What the action declared at a line does, for the editor. Nothing if it is so short
    /// that its code says the same.
    pub fn brief(&self, file: u32, line: usize) -> Option<String> {
        const MOST: usize = 12;
        let action = self.actions.iter().find(|a| {
            a.file == file && a.line == line && !a.id.starts_with('<') && !a.body.is_empty()
        })?;
        let steps = self.show_steps(action);
        let mut lines: Vec<&str> = steps.lines().collect();
        if lines.len() < 2 {
            return None;
        }
        if lines.len() > MOST {
            lines.truncate(MOST);
            lines.push("…");
        }
        Some(lines.join("\n"))
    }

    fn show_types(&self) -> String {
        let mut out = String::new();
        let narrator = self.narrator();
        let fields = |fields: &[FieldDef]| {
            let each = fields.iter().map(|f| {
                let mut about: Vec<String> = Vec::new();
                about.extend(f.ty.as_ref().map(type_phrase));
                about.extend(f.default.as_ref().map(|d| format!("empieza en {}", narrator.value(d))));
                match about.as_slice() {
                    [] => format!("`{}`", f.name),
                    some => format!("`{}` ({})", f.name, some.join("; ")),
                }
            });
            listed(&each.collect::<Vec<_>>())
        };
        for s in &self.project.main.stmts {
            let line = match &s.kind {
                StmtKind::ShapeDecl { name, fields: fs, methods, contracts, .. } => {
                    let mut line = format!("- `{}` guarda {}.", plain_name(name), if fs.is_empty() { "nada".into() } else { fields(fs) });
                    if !contracts.is_empty() {
                        let names: Vec<String> = contracts.iter().map(|c| format!("`{}`", plain_name(c))).collect();
                        line.push_str(&format!(" Cumple {}.", listed(&names)));
                    }
                    if !methods.is_empty() {
                        let names: Vec<String> = methods.iter().map(|m| format!("`{}`", m.name)).collect();
                        line.push_str(&format!(" Sabe hacer: {}.", listed(&names)));
                    }
                    line
                }
                StmtKind::EnumDecl { name, variants, .. } => {
                    let each: Vec<String> = variants
                        .iter()
                        .map(|v| match v.fields.as_slice() {
                            [] => format!("`{}`", v.name),
                            some => format!("`{}` con {}", v.name, fields(some)),
                        })
                        .collect();
                    format!("- `{}` es una de estas opciones: {}.", plain_name(name), each.join(", "))
                }
                StmtKind::ContractDecl { name, methods } => {
                    let names: Vec<String> = methods.iter().map(|m| format!("`{}`", m.name)).collect();
                    format!("- `{}` es un contrato: quien lo cumple tiene {}.", plain_name(name), listed(&names))
                }
                _ => continue,
            };
            out.push_str(&line);
            let comment = doc::comment_above(self.text_of(0), s.span.line);
            if !comment.is_empty() {
                out.push_str(&format!(" {}", comment));
            }
            out.push('\n');
        }
        out
    }

    fn show_modules(&self) -> String {
        let mut out = String::new();
        for (path, _) in umbrix_ast::visit::uses_in(&self.project.main.stmts) {
            let Some(file) = self.project.imported(0, &path) else {
                continue;
            };
            let about = first_sentence(&summary(self.text_of(file)));
            let line = if about.is_empty() { String::new() } else { format!(": {}", about) };
            out.push_str(&format!("- `{}`{}\n", path, line));
        }
        out
    }

    /// What each action does outside, also through the library.
    fn show_effects(&self) -> String {
        // Direct uses, by effect.
        let mut direct: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for action in &self.actions {
            let mut natives: Vec<(usize, String)> = Vec::new();
            for_each_expr(&action.body, &mut |e| {
                if let Some((native, target)) = self.outside(e) {
                    if let Some(effect) = effect_of(&native) {
                        natives.push((effect, target));
                    }
                }
            });
            for (effect, target) in natives {
                let place = if action.id == "<0>" { String::new() } else { format!(" en `{}`", action.label) };
                let text = match (target.as_str(), place.as_str()) {
                    ("", "") => "al ejecutarlo".to_string(),
                    ("", _) => place.trim_start().to_string(),
                    _ => format!("{}{}", target, place),
                };
                let known = direct.entry(effect).or_default();
                if !known.contains(&text) {
                    known.push(text);
                }
            }
        }
        // Through the modules of the library.
        let mut through: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        let graph = LibraryGraph::new(self.project);
        for action in &self.actions {
            for_each_expr(&action.body, &mut |e| {
                let name = match &e.kind {
                    ExprKind::Ident(name) | ExprKind::ShapeInit { name, .. } => name,
                    _ => return,
                };
                if let Some(module) = graph.module_of(name) {
                    for effect in graph.effects(name) {
                        through.entry(effect).or_default().insert(module.clone());
                    }
                }
            });
        }
        let mut out = String::new();
        for (i, (title, _)) in EFFECTS.iter().enumerate() {
            let mut parts = Vec::new();
            if let Some(places) = direct.get(&i) {
                let more = places.len().saturating_sub(5);
                let shown: Vec<String> = places.iter().take(5).cloned().collect();
                parts.push(if more > 0 { format!("{} y {} más", shown.join(", "), more) } else { listed(&shown) });
            }
            if let Some(modules) = through.get(&i) {
                let names: Vec<String> = modules.iter().map(|m| format!("`{}`", m)).collect();
                parts.push(format!("a través de {}", listed(&names)));
            }
            if !parts.is_empty() {
                out.push_str(&format!("- {}: {}.\n", title, parts.join("; ")));
            }
        }
        if out.is_empty() {
            out.push_str("Nada: solo calcula y muestra resultados en pantalla.\n");
        }
        out
    }

    /// A native that touches the outside, and what it touches.
    fn outside(&self, e: &Expr) -> Option<(String, String)> {
        match &e.kind {
            ExprKind::Bridge { lang, .. } => Some(("puente".into(), format!("código {}", lang))),
            ExprKind::Call { callee, args } => {
                let Callee::Native(name) = callee_of(callee) else {
                    return None;
                };
                let which = usize::from(matches!(name.as_str(), "http.request" | "http.stream"));
                let target = match name.as_str() {
                    "input" => None,
                    _ => args.get(which),
                };
                let target = target.map(|a| self.narrator().value(a)).unwrap_or_default();
                let target = match name.as_str() {
                    "web.serve" | "http.serve" => format!("puerto {}", target),
                    _ => target,
                };
                Some((name, target))
            }
            _ => None,
        }
    }

    fn show_tree(&self) -> String {
        let mut out = format!("{}\n", self.actions[0].label);
        let mut told = HashSet::from([0]);
        self.branch(0, "", &mut vec![0], &mut told, &mut out);
        // What nobody calls from the program, like the entry points of a module.
        for (i, action) in self.actions.iter().enumerate() {
            let is_called = self.calls.iter().any(|c| c.contains(&i));
            if !told.contains(&i) && !is_called && action.file == 0 {
                told.insert(i);
                out.push_str(&format!("{} (nadie la llama en este programa)\n", action.label));
                self.branch(i, "", &mut vec![i], &mut told, &mut out);
            }
        }
        out
    }

    fn branch(&self, of: usize, margin: &str, path: &mut Vec<usize>, told: &mut HashSet<usize>, out: &mut String) {
        let calls = &self.calls[of];
        for (n, &i) in calls.iter().enumerate() {
            let is_last = n + 1 == calls.len();
            let label = &self.actions[i].label;
            let has_more = !self.calls[i].is_empty();
            let (note, goes_on) = if i == of {
                (" (se llama a sí misma)", false)
            } else if path.contains(&i) {
                (" (vuelve a empezar)", false)
            } else if !told.insert(i) && has_more {
                (" (ya está arriba)", false)
            } else {
                ("", true)
            };
            out.push_str(&format!("{}{} {}{}\n", margin, if is_last { "└─" } else { "├─" }, label, note));
            if goes_on && path.len() < 12 {
                path.push(i);
                let deeper = format!("{}{}", margin, if is_last { "   " } else { "│  " });
                self.branch(i, &deeper, path, told, out);
                path.pop();
            }
        }
    }
}

/// The library as a graph, to know what an action of it ends up touching.
struct LibraryGraph<'a> {
    bodies: HashMap<&'a str, (String, Vec<&'a Stmt>)>,
}

impl<'a> LibraryGraph<'a> {
    fn new(project: &'a Project) -> Self {
        let mut bodies = HashMap::new();
        for m in project.modules.iter().filter(|m| m.is_std) {
            let path = library_path(&m.path.to_string_lossy());
            for s in &m.program.stmts {
                match &s.kind {
                    StmtKind::ActDecl { name, body, .. } => {
                        bodies.insert(name.as_str(), (path.clone(), body.iter().collect()));
                    }
                    // Whoever makes a shape can use its actions.
                    StmtKind::ShapeDecl { name, methods, .. } => {
                        let all = methods.iter().flat_map(|m| &m.body).collect();
                        bodies.insert(name.as_str(), (path.clone(), all));
                    }
                    _ => {}
                }
            }
        }
        Self { bodies }
    }

    fn module_of(&self, name: &str) -> Option<&String> {
        self.bodies.get(name).map(|(path, _)| path)
    }

    fn effects(&self, name: &str) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut pending = vec![name];
        while let Some(name) = pending.pop() {
            if !seen.insert(name) {
                continue;
            }
            let Some((_, body)) = self.bodies.get(name) else {
                continue;
            };
            for_each_expr(body, &mut |e| match &e.kind {
                ExprKind::Ident(name) | ExprKind::ShapeInit { name, .. } => pending.push(name),
                ExprKind::Bridge { .. } => out.extend(effect_of("puente")),
                ExprKind::FieldAccess { object, field } => {
                    if let ExprKind::Ident(module) = &object.kind {
                        out.extend(native_name(module, field).and_then(|n| effect_of(&n)));
                    }
                }
                _ => {}
            });
        }
        out
    }
}

fn for_each_expr<'a>(stmts: &[&'a Stmt], on_expr: &mut dyn FnMut(&'a Expr)) {
    for s in stmts {
        walk_stmts(std::slice::from_ref(*s), &mut |_| {}, on_expr);
    }
}

/// Every action that is not inside another one.
fn collect<'a>(stmts: &'a [Stmt], file: u32, out: &mut Vec<Action<'a>>) {
    for s in stmts {
        match &s.kind {
            StmtKind::ActDecl { name, params, return_type, body, .. } => out.push(Action {
                id: name.clone(),
                label: plain_name(name),
                file,
                line: s.span.line,
                params,
                returns: return_type.as_ref(),
                body: body.iter().collect(),
            }),
            StmtKind::ShapeDecl { name, methods, .. } => {
                for m in methods {
                    let label = format!("{}.{}", plain_name(name), m.name);
                    out.push(Action {
                        id: label.clone(),
                        label,
                        file,
                        line: m.span.line,
                        params: &m.params,
                        returns: m.return_type.as_ref(),
                        body: m.body.iter().collect(),
                    });
                }
            }
            _ => {}
        }
    }
}

fn gives_something(body: &[&Stmt]) -> bool {
    let mut found = false;
    for s in body {
        walk_stmts(
            std::slice::from_ref(*s),
            &mut |s| {
                if let StmtKind::Give(Some(e)) = &s.kind {
                    found |= !gives_nothing(e);
                }
            },
            &mut |_| {},
        );
    }
    found
}

/// `nulo`, or a call to a native that gives nothing, like `fs.write`.
fn gives_nothing(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Null => true,
        ExprKind::Call { callee, .. } => match callee_of(callee) {
            Callee::Native(name) => {
                let (module, short) = name.split_once('.').unwrap_or(("", &name));
                let native = crate::lsp::docs::native(module, short);
                let gives = native.map(|n| n.ty());
                matches!(gives, Some(Type::Act { ret, .. }) if *ret == Type::Void)
            }
            _ => false,
        },
        _ => false,
    }
}

/// Up to the first full stop or the first empty line.
fn first_sentence(text: &str) -> String {
    let first = text.split("\n\n").next().unwrap_or_default().replace('\n', " ");
    let end = first.find(". ").unwrap_or(first.len());
    first[..end].trim().trim_end_matches('.').to_string()
}

/// `<umbrix>/std/csv.urx` and `/x/std/csv.urx` are `std/csv`.
fn library_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let name = path.rsplit('/').next().unwrap_or(&path);
    format!("std/{}", name.trim_end_matches(".urx"))
}

fn module_label(project: &Project, file: u32) -> String {
    let name = project.sources.get(file).map_or("", |(name, _)| name);
    let shown = shown_path(name);
    shown.rsplit('/').next().unwrap_or(&shown).to_string()
}

/// The comment at the top of a file: a block, or the lines with `#`.
fn summary(source: &str) -> String {
    let block = doc::header(source);
    if !block.is_empty() {
        return block;
    }
    let lines: Vec<&str> = source
        .trim_start_matches('\u{feff}')
        .lines()
        .take_while(|l| l.starts_with('#') && !l.starts_with("###"))
        .map(|l| l.trim_start_matches('#').trim_start_matches(' '))
        .collect();
    lines.join("\n").trim().to_string()
}

fn write_step(step: &Step, mark: &str, depth: usize, out: &mut String) {
    let margin = "   ".repeat(depth);
    if !step.note.is_empty() {
        out.push_str(&format!("{}{}({})\n", margin, " ".repeat(mark.chars().count()), step.note));
    }
    let end = if step.inner.is_empty() && !step.text.ends_with(['.', ':']) { "." } else { "" };
    out.push_str(&format!("{}{}{}{}\n", margin, mark, step.text, end));
    for inner in &step.inner {
        write_step(inner, "- ", depth + 1, out);
    }
}
