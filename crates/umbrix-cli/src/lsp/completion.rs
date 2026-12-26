//! What can be written at the cursor.

use super::analysis::Analysis;
use super::navigation::markdown;
use super::signature::parameters;
use super::text::Source;
use super::{docs, folder_of, json, library, scope, Answer, Server, Spot};
use std::collections::HashSet;
use std::path::Path;
use umbrix_ast::natives::{module_names, NATIVES};
use umbrix_ast::{ExprKind, StmtKind};
use umbrix_eval::modules::{is_private, plain_name, Meaning, PACKAGES_DIR};
use umbrix_eval::Value;
use umbrix_lexer::{Token, TokenKind};
use umbrix_typecheck::{Declaration, Kind, Members};

/// Numbers that the protocol gives to each kind.
const METHOD: usize = 2;
const FUNCTION: usize = 3;
const FIELD: usize = 5;
const VARIABLE: usize = 6;
const INTERFACE: usize = 8;
const MODULE: usize = 9;
const PROPERTY: usize = 10;
const ENUM: usize = 13;
const KEYWORD: usize = 14;
const SNIPPET: usize = 15;
const FOLDER: usize = 19;
const ENUM_MEMBER: usize = 20;
const CONSTANT: usize = 21;
const STRUCT: usize = 22;

/// A name that nobody writes, to read a program where one is missing.
const PLACEHOLDER: &str = "x__";

const SNIPPETS: &[(&str, &str, &str)] = &[
    ("accion", "Acción con bloque", "accion ${1:nombre}(${2:x: int}) -> ${3:int} {\n\t$0\n}"),
    ("accion corta", "Acción de una línea", "accion ${1:nombre}(${2:x: int}) => $0"),
    ("si", "Condición", "si ${1:condicion} {\n\t$0\n}"),
    ("si sino", "Condición con alternativa", "si ${1:condicion} {\n\t$2\n} sino {\n\t$0\n}"),
    ("bucle en", "Recorrer una lista", "bucle ${1:item} en ${2:lista} {\n\t$0\n}"),
    ("bucle rango", "Contar", "bucle ${1:i} en ${2:1}..=${3:10} {\n\t$0\n}"),
    ("bucle rango paso", "Contar de varios en varios", "bucle ${1:i} en ${2:0}..${3:100} paso ${4:10} {\n\t$0\n}"),
    ("bucle clave valor", "Recorrer un mapa", "bucle ${1:clave}, ${2:valor} en ${3:mapa} {\n\t$0\n}"),
    ("bucle mientras", "Repetir mientras se cumpla", "bucle mientras ${1:condicion} {\n\t$0\n}"),
    ("segun", "Elegir entre casos", "segun ${1:valor} {\n\t${2:caso} => $3\n\t_ => $0\n}"),
    ("intentar", "Seguir aunque algo falle", "intentar {\n\t$1\n} si_falla ${2:motivo} {\n\t$0\n}"),
    ("estructura", "Estructura con campos", "estructura ${1:Nombre} {\n\t${2:campo}: ${3:text}$0\n}"),
    ("estructura con contrato", "Estructura que cumple un contrato", "estructura ${1:Nombre}: ${2:Contrato} {\n\t${3:campo}: ${4:text}\n\taccion ${5:metodo}(self) => $0\n}"),
    ("contrato", "Acciones que otras estructuras deben tener", "contrato ${1:Nombre} {\n\taccion ${2:metodo}(self) -> ${3:text}$0\n}"),
    ("opciones", "Conjunto de opciones", "opciones ${1:Estado} { ${2:Activo}, ${3:Inactivo} }$0"),
    ("opciones con datos", "Opciones que llevan datos", "opciones ${1:Figura} {\n\t${2:Circulo}(${3:radio: float}),\n\t${4:Punto}$0\n}"),
    ("paralelo", "Tarea en segundo plano", "fijo ${1:tarea} = paralelo {\n\t$0\n}"),
    ("usar", "Importar un módulo", "usar \"${1:std/}\"$0"),
    ("usar como", "Importar un módulo con otro nombre", "usar \"${1:std/csv}\" como ${2:csv}$0"),
];

const TYPES: &[(&str, &str)] = &[
    ("int", "Número entero"),
    ("float", "Número decimal"),
    ("text", "Texto"),
    ("bytes", "Datos binarios: números de 0 a 255"),
    ("bool", "`verdadero` o `falso`"),
    ("map", "Mapa de claves y valores"),
    ("tensor", "Muchos números en una tabla, para calcular con todos a la vez"),
    ("any", "Cualquier valor"),
    ("void", "Nada"),
];

/// How early each group appears: first what belongs to the program.
#[derive(Clone, Copy)]
enum Order {
    Fields = 0,
    Locals = 1,
    Globals = 2,
    Words = 3,
    Natives = 4,
    ShortNames = 5,
    Library = 6,
}

fn item(label: &str, kind: usize, order: Order, detail: &str) -> Value {
    json::object([
        ("label", json::text(label)),
        ("kind", json::int(kind)),
        ("detail", json::text(detail)),
        ("sortText", json::text(format!("{}{}", order as u8, label))),
    ])
}

fn explained(item: Value, text: Option<impl AsRef<str>>) -> Value {
    if let Some(text) = text {
        json::set(&item, "documentation", markdown(text.as_ref().to_string()));
    }
    item
}

fn kind_number(kind: Kind) -> usize {
    match kind {
        Kind::Constant => CONSTANT,
        Kind::Variable | Kind::Parameter => VARIABLE,
        Kind::Action => FUNCTION,
        Kind::Method => METHOD,
        Kind::Shape => STRUCT,
        Kind::Contract => INTERFACE,
        Kind::Options => ENUM,
        Kind::Field => FIELD,
        Kind::Option => ENUM_MEMBER,
    }
}

fn first_line(description: &str) -> String {
    let plain = plain_name(description);
    let line = plain.lines().next().unwrap_or_default();
    line.trim_end_matches(" {").to_string()
}

fn declared_item(analysis: &Analysis, d: &Declaration, order: Order) -> Value {
    let name = plain_name(&d.name);
    let found = item(&name, kind_number(d.kind), order, &first_line(&d.description));
    let target = analysis.target_of(d.at, &d.name);
    explained(found, target.and_then(|t| analysis.comment_of(t)))
}

fn native_items(module: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for n in NATIVES.iter().filter(|n| n.module == module) {
        let kind = if n.is_constant() { CONSTANT } else { FUNCTION };
        // The Spanish name goes first when there is one.
        let names = n.aliases.iter().chain([&n.name]);
        for (i, name) in names.filter(|n| !is_private(n)).enumerate() {
            let order = if i == 0 { Order::Natives } else { Order::ShortNames };
            let found = item(name, kind, order, &docs::label(n, name));
            out.push(explained(found, docs::meaning(n)));
        }
    }
    out
}

/// Whether the letters of `typed` appear in `name` in order.
fn matches(name: &str, typed: &str) -> bool {
    let mut letters = name.chars().flat_map(char::to_lowercase);
    typed
        .chars()
        .flat_map(char::to_lowercase)
        .all(|c| letters.any(|l| l == c))
}

struct Cursor<'a> {
    offset: usize,
    /// Where the name being written starts.
    start: usize,
    typed: &'a str,
    /// Tokens before that name.
    before: &'a [Token],
}

impl Server {
    pub fn completion(&mut self, spot: &Spot) -> Answer {
        let main = spot.analysis.main();
        let text = main.source.as_str();
        let offset = spot.offset;
        if let Some(items) = self.module_paths(&main.source, &main.path, offset) {
            return Ok(json::list(items));
        }
        if !scope::is_code(text, offset) {
            return Ok(Value::Void);
        }
        let start = main.source.word_at(offset).start;
        let tokens = main.tokens();
        let cursor = Cursor {
            offset,
            start,
            typed: &text[start..offset],
            before: &tokens[..tokens
                .partition_point(|t| t.span.end <= start && t.kind != TokenKind::Eof)],
        };
        let after_dot = matches!(
            cursor.before.last(),
            Some(t) if t.span.end == start
                && matches!(t.kind, TokenKind::Dot | TokenKind::QuestionDot)
        );
        if after_dot {
            return Ok(json::list(self.members(spot, &cursor)));
        }
        if cursor.typed.starts_with(|c: char| c.is_ascii_digit()) || names_something(&cursor) {
            return Ok(Value::Void);
        }
        if is_type_position(cursor.before) {
            return Ok(json::list(type_items(&spot.analysis)));
        }
        let mut items = self.fields_to_fill(spot, &cursor);
        items.extend(names(&spot.analysis, offset));
        items.extend(type_items(&spot.analysis));
        // Part of the program may be missing from a text with mistakes.
        let last = self.documents.get(&spot.uri).and_then(|d| d.complete.as_ref());
        if let (false, Some(last)) = (spot.analysis.complete, last) {
            items.extend(names(last, 0));
        }
        items.extend(self.words());
        items.extend(native_items(""));
        items.extend(
            module_names()
                .into_iter()
                .map(|m| item(m, MODULE, Order::Natives, "Módulo de Umbrix")),
        );
        // The library has hundreds of actions: they wait for the first letters.
        let is_short = cursor.typed.chars().count() < 2;
        if !is_short {
            items.extend(self.library_items(&spot.analysis, cursor.typed));
        }
        let mut seen = HashSet::new();
        items.retain(|i| match i {
            Value::Map(m) => {
                let m = m.borrow();
                let of = |key| m.get(key).map(|v| v.to_string()).unwrap_or_default();
                seen.insert((of("label"), of("kind") == SNIPPET.to_string()))
            }
            _ => false,
        });
        Ok(json::object([
            ("isIncomplete", Value::Bool(is_short)),
            ("items", json::list(items)),
        ]))
    }

    // ---------- After a dot ----------

    fn members(&self, spot: &Spot, cursor: &Cursor) -> Vec<Value> {
        let analysis = &spot.analysis;
        if let [rest @ .., owner, _dot] = cursor.before {
            let is_alone = !matches!(
                rest.last().map(|t| &t.kind),
                Some(TokenKind::Dot | TokenKind::QuestionDot)
            );
            if let (TokenKind::Ident(name), true) = (&owner.kind, is_alone) {
                let is_local = scope::locals_at(&analysis.project.main.stmts, cursor.offset)
                    .iter()
                    .any(|(n, _)| n == name);
                match analysis.meaning(0, name) {
                    _ if is_local => {}
                    Some(Meaning::Module(module)) => {
                        let exports = analysis.exports(*module);
                        let shown = exports
                            .into_iter()
                            .map(|d| declared_item(analysis, d, Order::Fields));
                        return shown.collect();
                    }
                    None if module_names().contains(&name.as_str()) => return native_items(name),
                    _ => {}
                }
            }
            if matches!(owner.kind, TokenKind::Int(_) | TokenKind::Float(_)) {
                return Vec::new();
            }
        }
        members_at(analysis, cursor.start)
            .or_else(|| self.members_with_help(spot, cursor))
            .or_else(|| self.members_before(spot, cursor))
            .unwrap_or_default()
    }

    /// Reads the program with a name in the place where one is missing, trying what the
    /// unfinished line may need to make sense.
    fn members_with_help(&self, spot: &Spot, cursor: &Cursor) -> Option<Vec<Value>> {
        let main = spot.analysis.main();
        let text = main.source.as_str();
        let line = main.source.line_of(cursor.start);
        let line_start = main.source.line_start(line);
        let line_end = line_start + main.source.line(line).len();
        let name = if cursor.typed.is_empty() { PLACEHOLDER } else { "" };
        let mut closing = String::new();
        for t in cursor.before.iter().filter(|t| t.span.start >= line_start) {
            match t.kind {
                TokenKind::LParen => closing.insert(0, ')'),
                TokenKind::LBracket => closing.insert(0, ']'),
                TokenKind::LBrace => closing.insert(0, '}'),
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace
                    if !closing.is_empty() =>
                {
                    closing.remove(0);
                }
                _ => {}
            }
        }
        let rest = &text[cursor.offset..];
        let next_line = &text[line_end..];
        let attempts = [
            format!("{name}{rest}"),
            // Inside `segun`, a case.
            format!("{name} => nulo{rest}"),
            format!("{name}{closing}{next_line}"),
            // `si cliente.`, `bucle x en caja.`
            format!("{name} {{ }}{next_line}"),
        ];
        attempts.iter().find_map(|end| {
            let patched = format!("{}{}", &text[..cursor.offset], end);
            let again = Analysis::new(&main.path, &patched, folder_of(&main.path), &|p| {
                self.unsaved(p)
            });
            members_at(&again, cursor.start)
        })
    }

    /// What the same words offered the last time that the whole text made sense.
    fn members_before(&self, spot: &Spot, cursor: &Cursor) -> Option<Vec<Value>> {
        let text = spot.analysis.main().source.as_str();
        let line = spot.analysis.main().source.line_of(cursor.start);
        let from = spot.analysis.main().source.line_start(line);
        let words = |c: char| c.is_alphanumeric() || "._?".contains(c);
        let object = &text[from..cursor.start];
        let object = &object[object.trim_end_matches(words).len()..];
        let last = self.documents.get(&spot.uri)?.complete.as_ref()?;
        let old = last.main().source.as_str();
        let mut all = last.index.members.iter().filter(|m| m.span.file == 0);
        all.find(|m| {
            let before = old.get(..m.span.end).unwrap_or_default();
            let whole = before.strip_suffix(object).map(|b| !b.ends_with(words));
            object.len() > 1 && whole == Some(true)
        })
        .map(member_items)
    }

    // ---------- Elsewhere ----------

    /// Fields of `Punto { ` and names of the parameters of `reserva(`.
    fn fields_to_fill(&self, spot: &Spot, cursor: &Cursor) -> Vec<Value> {
        let analysis = &spot.analysis;
        let last = cursor.before.last().map(|t| &t.kind);
        if !matches!(last, Some(TokenKind::LBrace | TokenKind::LParen | TokenKind::Comma)) {
            return Vec::new();
        }
        let named = |name: &str, detail: &str| {
            let found = item(&format!("{}:", name), PROPERTY, Order::Fields, detail);
            json::set(&found, "insertText", json::text(format!("{}: ", name)));
            found
        };
        let Some(open) = open_bracket(cursor.before) else {
            return Vec::new();
        };
        let owner = open.checked_sub(1).map(|i| &cursor.before[i]);
        let Some(TokenKind::Ident(name)) = owner.map(|t| &t.kind) else {
            return Vec::new();
        };
        if cursor.before[open].kind == TokenKind::LBrace {
            let shape = match analysis.meaning(0, name) {
                Some(Meaning::Global(last)) => analysis.global(last),
                _ => None,
            };
            let Some(shape) = shape.filter(|d| d.kind == Kind::Shape) else {
                return Vec::new();
            };
            let given: HashSet<&str> = cursor.before[open..]
                .windows(2)
                .filter(|w| w[1].kind == TokenKind::Colon)
                .filter_map(|w| match &w[0].kind {
                    TokenKind::Ident(n) => Some(n.as_str()),
                    _ => None,
                })
                .collect();
            let description = plain_name(&shape.description);
            return description
                .lines()
                .filter_map(|l| l.strip_prefix("    "))
                .filter(|l| !l.starts_with("accion "))
                .filter_map(|l| Some((l.split_once(':')?.0, l)))
                .filter(|(n, _)| !given.contains(n))
                .map(|(n, l)| named(n, l))
                .collect();
        }
        let action = analysis.use_at(owner.map_or(0, |t| t.span.end));
        let action = action.filter(|u| u.target.is_some() && u.description.contains('('));
        action.map_or(Vec::new(), |u| {
            parameters(&u.description)
                .into_iter()
                .map(|r| &u.description[r])
                .map(|p| (p.split([':', ' ']).next().unwrap_or(p), p))
                .map(|(n, p)| named(n, p))
                .collect()
        })
    }

    fn words(&self) -> Vec<Value> {
        let words = docs::WORDS.iter().map(|w| {
            let detail = format!("{} / {}", w.name, w.short);
            explained(item(w.name, KEYWORD, Order::Words, &detail), Some(w.meaning))
        });
        let snippets = SNIPPETS.iter().map(|(label, detail, body)| {
            let found = item(label, SNIPPET, Order::Words, detail);
            json::set(&found, "insertText", json::text(body));
            // 2: with places to fill in.
            json::set(&found, "insertTextFormat", json::int(2));
            found
        });
        words
            .chain(snippets.filter(|_| self.snippets))
            .collect()
    }

    /// Actions of modules that are not imported. Choosing one also imports it.
    fn library_items(&self, analysis: &Analysis, typed: &str) -> Vec<Value> {
        let loaded: HashSet<String> = analysis
            .files
            .iter()
            .filter(|f| f.is_std)
            .map(super::navigation::module_name)
            .collect();
        let library = self.library.get_or_init(library::read);
        let mut out = Vec::new();
        for module in library.iter().filter(|m| !loaded.contains(&m.path)) {
            for action in module.actions.iter().filter(|a| matches(&a.name, typed)) {
                if analysis.meaning(0, &action.name).is_some() {
                    continue;
                }
                let found = item(&action.name, FUNCTION, Order::Library, &action.label);
                let text = format!(
                    "{}\n\nAgrega `usar \"{}\"`.",
                    action.comment.as_deref().unwrap_or_default(),
                    module.path
                );
                json::set(&found, "additionalTextEdits", json::list([import_edit(analysis, &module.path)]));
                let place = json::object([("description", json::text(&module.path))]);
                json::set(&found, "labelDetails", place);
                out.push(explained(found, Some(text.trim())));
            }
        }
        out
    }

    /// Modules after `usar "`.
    fn module_paths(&self, source: &Source, path: &Path, offset: usize) -> Option<Vec<Value>> {
        let line = source.line_of(offset);
        let before = &source.as_str()[source.line_start(line)..offset];
        let rest = before.trim_start();
        let rest = rest.strip_prefix("usar").or_else(|| rest.strip_prefix("use"))?;
        let typed = rest.trim_start().strip_prefix('"')?;
        if typed.contains('"') || !rest.starts_with([' ', '\t']) {
            return None;
        }
        let range = source.write_range(offset - typed.len(), offset);
        let entry = |name: &str, kind: usize, detail: &str| {
            let found = item(name, kind, Order::Fields, detail);
            let edit = json::object([
                ("range", range.clone()),
                ("newText", json::text(name)),
            ]);
            json::set(&found, "textEdit", edit);
            json::set(&found, "filterText", json::text(name));
            found
        };
        let mut out = Vec::new();
        let folder = folder_of(path);
        let (inside, _) = typed.rsplit_once('/').unwrap_or(("", ""));
        let prefix = if inside.is_empty() {
            String::new()
        } else {
            format!("{}/", inside)
        };
        for found in std::fs::read_dir(folder.join(inside)).into_iter().flatten().flatten() {
            let name = found.file_name().to_string_lossy().to_string();
            let is_dir = found.path().is_dir();
            if name.starts_with('.') || found.path() == path {
                continue;
            }
            if let Some(stem) = name.strip_suffix(".urx") {
                out.push(entry(&format!("{prefix}{stem}"), MODULE, "Archivo del proyecto"));
            } else if is_dir && name != "target" && name != "node_modules" {
                out.push(entry(&format!("{prefix}{name}/"), FOLDER, "Carpeta"));
            }
        }
        for folder in folder.ancestors() {
            for found in std::fs::read_dir(folder.join(PACKAGES_DIR)).into_iter().flatten().flatten() {
                let name = found.file_name().to_string_lossy().to_string();
                if !name.starts_with('.') {
                    out.push(entry(name.trim_end_matches(".urx"), MODULE, "Paquete instalado"));
                }
            }
        }
        let library = self.library.get_or_init(library::read);
        for module in library {
            let summary = module.summary.lines().next().unwrap_or_default();
            out.push(entry(&module.path, MODULE, summary));
        }
        Some(out)
    }
}

/// The edit that imports a module, after the other imports.
pub fn import_edit(analysis: &Analysis, module: &str) -> Value {
    let source = &analysis.main().source;
    let text = source.as_str();
    let imports = analysis.project.main.stmts.iter();
    let last = imports
        .filter(|s| matches!(s.kind, StmtKind::Use { .. }))
        .map(|s| s.span.end)
        .max();
    let line = match last {
        Some(end) => source.line_of(end) + 1,
        // After the comment that explains the file.
        None if text.trim_start().starts_with("###") => {
            let open = text.find("###").unwrap_or(0);
            let close = text[open + 3..].find("###").map_or(0, |i| open + 3 + i);
            source.line_of(close) + 1
        }
        None => 0,
    };
    let at = source.line_start(line);
    // A last line without its break.
    let glue = if at > 0 && !text[..at].ends_with('\n') { "\n" } else { "" };
    json::object([
        ("range", source.write_range(at, at)),
        ("newText", json::text(format!("{}usar \"{}\"\n", glue, module))),
    ])
}

/// Variables, actions and types of the program that can be used at `offset`.
fn names(analysis: &Analysis, offset: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let locals = scope::locals_at(&analysis.project.main.stmts, offset);
    for (name, at) in locals.iter().rev() {
        let mut noted = analysis.index.declarations.iter().rev();
        let found = noted.find(|d| d.name == *name && d.at.start == at.start && d.at.file == 0);
        out.push(match found {
            Some(d) => declared_item(analysis, d, Order::Locals),
            None => item(name, VARIABLE, Order::Locals, ""),
        });
    }
    let Some(visible) = analysis.project.names.visible.get(&0) else {
        return out;
    };
    let mut visible: Vec<_> = visible.iter().collect();
    visible.sort_by_key(|(name, _)| name.as_str());
    for (name, meaning) in visible {
        match meaning {
            Meaning::Global(last) => {
                if let Some(d) = analysis.global(last) {
                    let order = match analysis.file(d.at.file) {
                        Some(f) if f.is_std => Order::Natives,
                        _ => Order::Globals,
                    };
                    out.push(declared_item(analysis, d, order));
                }
            }
            Meaning::Module(module) => {
                let path = analysis.file(*module).map(super::navigation::module_name);
                let detail = format!("usar \"{}\" como {}", path.unwrap_or_default(), name);
                out.push(item(name, MODULE, Order::Globals, &detail));
            }
            Meaning::Ambiguous(..) => {}
        }
    }
    out
}

fn type_items(analysis: &Analysis) -> Vec<Value> {
    let simple = TYPES
        .iter()
        .map(|(name, detail)| item(name, KEYWORD, Order::Words, detail));
    let own = analysis.index.types.iter().filter(|d| {
        let name = plain_name(&d.name);
        matches!(analysis.meaning(0, &name), Some(Meaning::Global(last)) if *last == d.name)
    });
    own.map(|d| declared_item(analysis, d, Order::Globals))
        .chain(simple)
        .collect()
}

fn member_items(members: &Members) -> Vec<Value> {
    let show = |(name, description): &(String, String)| {
        let kind = if description.starts_with("accion ") {
            METHOD
        } else if description.starts_with("opción ") {
            ENUM_MEMBER
        } else {
            FIELD
        };
        let detail = first_line(description.trim_start_matches("fijo "));
        item(name, kind, Order::Fields, &detail)
    };
    members.names.iter().map(show).collect()
}

/// What can follow the dot that ends at `dot_end`, if the program says it.
fn members_at(analysis: &Analysis, dot_end: usize) -> Option<Vec<Value>> {
    let mut all = analysis.index.members.iter();
    let known = all.find(|m| m.span.file == 0 && m.span.end == dot_end);
    known
        .map(member_items)
        .or_else(|| Some(keys_of_map(analysis, dot_end)).filter(|keys| !keys.is_empty()))
}

/// For `config.`, the keys that `fijo config = { ... }` was written with.
fn keys_of_map(analysis: &Analysis, dot_end: usize) -> Vec<Value> {
    let source = &analysis.main().source;
    let dot = source.as_str()[..dot_end].trim_end_matches(['.', '?']).len();
    let Some(target) = analysis.use_at(dot).and_then(|u| u.target) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (number, program) in analysis.programs().filter(|(n, _)| *n == target.0) {
        umbrix_ast::visit::walk_stmts(
            &program.stmts,
            &mut |s| {
                let StmtKind::Binding { name, value, .. } = &s.kind else {
                    return;
                };
                let ExprKind::Map(entries) = &value.kind else {
                    return;
                };
                if analysis.target_of(s.span, name) == Some((number, target.1)) {
                    found.extend(entries.iter().map(|(k, _)| k.clone()));
                }
            },
            &mut |_| {},
        );
    }
    let is_name = |k: &&String| !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_');
    found
        .iter()
        .filter(is_name)
        .map(|k| item(k, FIELD, Order::Fields, "Clave del mapa"))
        .collect()
}

/// Position of the innermost bracket still open.
fn open_bracket(tokens: &[Token]) -> Option<usize> {
    let mut depth = 0usize;
    tokens.iter().rposition(|t| match t.kind {
        TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
            depth += 1;
            false
        }
        TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace if depth == 0 => true,
        TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
            depth -= 1;
            false
        }
        _ => false,
    })
}

/// Whether the person is making up a name: nothing can be suggested.
fn names_something(cursor: &Cursor) -> bool {
    let Some(last) = cursor.before.last() else {
        return false;
    };
    match &last.kind {
        TokenKind::Def | TokenKind::Var | TokenKind::Act | TokenKind::Shape => true,
        TokenKind::Backslash => true,
        TokenKind::Ident(w) => {
            matches!(w.as_str(), "opciones" | "enum" | "contrato" | "contract" | "como" | "as")
        }
        // `accion f(`: the parameters are new names too.
        TokenKind::LParen | TokenKind::Comma => open_bracket(cursor.before)
            .filter(|open| cursor.before[*open].kind == TokenKind::LParen)
            .and_then(|open| open.checked_sub(2))
            .is_some_and(|i| cursor.before[i].kind == TokenKind::Act),
        _ => false,
    }
}

/// After `->`, `fijo x:`, `accion f(a:` or the field of a structure.
fn is_type_position(before: &[Token]) -> bool {
    let kind = |i: usize| before.len().checked_sub(i).map(|i| &before[i].kind);
    match kind(1) {
        Some(TokenKind::Arrow) => true,
        Some(TokenKind::Colon) => {
            if matches!(kind(3), Some(TokenKind::Def | TokenKind::Var | TokenKind::Shape)) {
                return true;
            }
            let Some(open) = open_bracket(before) else {
                return false;
            };
            // Back to the word that starts the declaration.
            let line = before[open].span.line;
            let header = before[..open].iter().rev().take_while(|t| t.span.line == line);
            let mut names = 0;
            for t in header {
                match &t.kind {
                    TokenKind::Act | TokenKind::Shape => return names <= 6,
                    TokenKind::Ident(_)
                    | TokenKind::Colon
                    | TokenKind::Comma
                    | TokenKind::Lt
                    | TokenKind::Gt => names += 1,
                    _ => return false,
                }
            }
            false
        }
        _ => false,
    }
}
