//! Changes a name everywhere it means the same. The result is checked before offering it:
//! a rename never leaves new errors nor makes a name mean something else.

use super::analysis::{Analysis, Target, Use};
use super::json;
use super::navigation::{is_foreign, same_methods, Place};
use super::text::Source;
use super::{docs, folder_of, Answer, Refusal, Server, Spot};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{AssignTarget, Diagnostic, ExprKind, Span, StmtKind};
use umbrix_eval::modules::plain_name;
use umbrix_lexer::{keyword, Lexer, TokenKind};
use umbrix_typecheck::Kind;

/// Methods that the runtime calls by their name.
const SPECIAL_METHODS: &[&str] = &[
    "mas", "plus", "menos", "minus", "por", "times", "entre", "over", "resto", "rem", "negar",
    "negate", "igual", "equals", "comparar", "compare", "a_texto", "to_text", "con_formato",
    "to_format", "siguiente", "next",
];

struct Edit {
    start: usize,
    end: usize,
    text: String,
    /// Where the new name is inside `text`.
    name_at: usize,
}

/// Where a byte of the old text is after the edits before it.
fn moved(edits: &[Edit], position: usize) -> usize {
    let before = edits.iter().filter(|e| e.start < position);
    before.fold(position, |at, e| at + e.text.len() - (e.end - e.start))
}

fn apply(text: &str, edits: &[Edit]) -> String {
    let mut out = String::new();
    let mut from = 0;
    for e in edits {
        out.push_str(&text[from..e.start]);
        out.push_str(&e.text);
        from = e.end;
    }
    out + &text[from..]
}

impl Server {
    pub fn prepare_rename(&mut self, spot: &Spot) -> Answer {
        let (found, _) = renamable(spot)?;
        let source = &spot.analysis.main().source;
        Ok(json::object([
            ("range", source.write_range(found.range.start, found.range.end)),
            ("placeholder", json::text(&found.name)),
        ]))
    }

    pub fn rename(&mut self, spot: &Spot, new: &str) -> Answer {
        let (found, target) = renamable(spot)?;
        let old = found.name.as_str();
        if new == old {
            return Ok(json::object([("changes", json::object([]))]));
        }
        let kind = spot.analysis.kind_of(target);
        check_name(new, kind)?;

        let programs = self.programs_with(spot, &[old, new]);
        let first = spot
            .analysis
            .place(target)
            .ok_or_else(|| Refusal::because("No se encontró la declaración"))?;
        let targets = same_methods(&programs, first);
        if matches!(kind, Some(Kind::Field | Kind::Method | Kind::Option)) {
            check_loose_fields(&programs, old)?;
        }
        let edits = find_edits(&programs, &targets, old, new)?;
        self.check_result(&programs, &targets, &edits, new)?;

        let changes = json::object([]);
        for (path, edits) in &edits {
            let Some(source) = source_of(&programs, path) else {
                continue;
            };
            let list = edits.iter().map(|e| {
                json::object([
                    ("range", source.write_range(e.start, e.end)),
                    ("newText", json::text(&e.text)),
                ])
            });
            json::set(&changes, &self.uri_of(path), json::list(list));
        }
        Ok(json::object([("changes", changes)]))
    }

    /// Reads again every program with the edits made.
    fn check_result(
        &self,
        programs: &[Rc<Analysis>],
        targets: &HashSet<Place>,
        edits: &BTreeMap<PathBuf, Vec<Edit>>,
        new: &str,
    ) -> Result<(), Refusal> {
        let none = Vec::new();
        let edits_of = |path: &Path| edits.get(path).unwrap_or(&none);
        let texts: BTreeMap<&PathBuf, String> = edits
            .iter()
            .filter_map(|(path, e)| Some((path, apply(source_of(programs, path)?.as_str(), e))))
            .collect();
        let open = |path: &Path| {
            let changed = texts.iter().find(|(p, _)| p.as_path() == path);
            changed.map(|(_, t)| t.clone()).or_else(|| self.unsaved(path))
        };
        let new_targets: HashSet<Place> = targets
            .iter()
            .map(|(path, start)| {
                let list = edits_of(path);
                let inside = list.iter().find(|e| e.start == *start).map_or(0, |e| e.name_at);
                (path.clone(), moved(list, *start) + inside)
            })
            .collect();
        for program in programs {
            let main = program.main();
            let text = open(&main.path).unwrap_or_else(|| main.source.as_str().to_string());
            let after = Analysis::new(&main.path, &text, folder_of(&main.path), &open);
            if let Some(error) = new_error(program, &after) {
                let place = after.file(error.span.file).map(|f| {
                    let (line, _) = f.source.position(error.span.start);
                    let name = f.path.file_name().unwrap_or_default().to_string_lossy();
                    format!("{}, línea {}", name, line + 1)
                });
                return Err(Refusal::because(format!(
                    "Con el nombre '{}' el programa tendría un error en {}: {}",
                    new,
                    place.unwrap_or_default(),
                    plain_name(&error.message)
                )));
            }
            // Whatever has the new name must be what was renamed, and nothing else.
            let mut expected: HashSet<Place> = HashSet::new();
            for (number, _) in program.programs() {
                if let Some(file) = program.file(number) {
                    let list = edits_of(&file.path);
                    expected.extend(
                        list.iter()
                            .map(|e| (file.path.clone(), moved(list, e.start) + e.name_at)),
                    );
                }
            }
            let actual: HashSet<Place> = after
                .uses()
                .filter(|u| {
                    let place = u.target.and_then(|t| after.place(t));
                    place.is_some_and(|p| new_targets.contains(&p))
                })
                .filter_map(|u| after.place((u.file, u.range.start)))
                .collect();
            if expected != actual {
                return Err(Refusal::because(format!(
                    "'{}' ya se usa cerca de aquí y se confundirían. Elige otro nombre",
                    new
                )));
            }
        }
        Ok(())
    }
}

fn source_of<'a>(programs: &'a [Rc<Analysis>], path: &Path) -> Option<&'a Source> {
    let mut files = programs.iter().flat_map(|p| &p.files);
    files.find(|f| f.path == path).map(|f| &f.source)
}

/// The name under the cursor and its declaration, if both belong to the user.
fn renamable(spot: &Spot) -> Result<(&Use, Target), Refusal> {
    let analysis = &spot.analysis;
    let word = analysis.main().source.word_at(spot.offset);
    let written = analysis.main().source.as_str().get(word).unwrap_or_default();
    let Some(found) = analysis.use_at(spot.offset) else {
        return Err(Refusal::because(if docs::word(written).is_some() {
            format!("'{}' es una palabra de Umbrix y no se puede renombrar", written)
        } else {
            "Aquí no hay un nombre que se pueda cambiar".to_string()
        }));
    };
    if !analysis.complete {
        return Err(Refusal::because(
            "Corrige primero los errores de sintaxis del programa",
        ));
    }
    let Some(target) = found.target else {
        return Err(Refusal::because(if found.name == "self" {
            "'self' siempre se llama así".to_string()
        } else {
            format!("'{}' es parte de Umbrix y no se puede renombrar", found.name)
        }));
    };
    let file = analysis
        .file(target.0)
        .ok_or_else(|| Refusal::because("No se encontró la declaración"))?;
    if is_foreign(file) {
        return Err(Refusal::because(format!(
            "'{}' pertenece a \"{}\", que no es parte de tu proyecto",
            found.name,
            super::navigation::module_name(file)
        )));
    }
    if analysis.kind_of(target) == Some(Kind::Method) && SPECIAL_METHODS.contains(&&*found.name) {
        return Err(Refusal::because(format!(
            "Umbrix llama a '{}' por su nombre, así que no se puede cambiar",
            found.name
        )));
    }
    Ok((found, target))
}

fn check_name(new: &str, kind: Option<Kind>) -> Result<(), Refusal> {
    let is_name = match Lexer::tokenize(new).as_deref() {
        Ok([only, end]) => {
            end.kind == TokenKind::Eof
                && matches!(&only.kind, TokenKind::Ident(n) if n == new)
                && keyword(new).is_none()
        }
        _ => false,
    };
    if !is_name {
        let why = if keyword(new).is_some() {
            format!("'{}' es una palabra de Umbrix y no puede ser un nombre", new)
        } else {
            format!("'{}' no es un nombre válido: usa letras, números y '_'", new)
        };
        return Err(Refusal::because(why));
    }
    let is_type = matches!(
        kind,
        Some(Kind::Shape | Kind::Contract | Kind::Options | Kind::Option)
    );
    if is_type && !new.starts_with(char::is_uppercase) {
        return Err(Refusal::because(
            "Los nombres de estructuras, contratos y opciones empiezan con mayúscula",
        ));
    }
    Ok(())
}

/// `x.nombre` when nobody knows what `x` is, or `x["nombre"]`: it could be the field to
/// rename, or not.
fn check_loose_fields(programs: &[Rc<Analysis>], name: &str) -> Result<(), Refusal> {
    for program in programs {
        let place = |at: Span| {
            let file = program.file(at.file)?;
            let (line, _) = file.source.position(at.start);
            let shown = file.path.file_name().unwrap_or_default().to_string_lossy();
            Some(format!("{}, línea {}", shown, line + 1))
        };
        let mut loose = program.index.loose.iter();
        if let Some(place) = loose.find(|(f, _)| f == name).and_then(|(_, at)| place(*at)) {
            return Err(Refusal::because(format!(
                "En {}, se usa '.{}' en un valor cuyo tipo no se conoce. Escribe su tipo (por ejemplo 'x: Tipo') para poder renombrar con seguridad",
                place, name
            )));
        }
        let mut by_text = None;
        for (_, own) in program.programs() {
            walk_stmts(
                &own.stmts,
                &mut |s| {
                    if let StmtKind::Assign {
                        target: AssignTarget::Index { index, .. },
                        ..
                    } = &s.kind
                    {
                        if index.kind == ExprKind::Text(name.to_string()) {
                            by_text = Some(index.span);
                        }
                    }
                },
                &mut |_| {},
            );
            walk_stmts(&own.stmts, &mut |_| {}, &mut |e| {
                if let ExprKind::Index { index, .. } = &e.kind {
                    if index.kind == ExprKind::Text(name.to_string()) {
                        by_text = Some(index.span);
                    }
                }
            });
        }
        if let Some(place) = by_text.and_then(place) {
            return Err(Refusal::because(format!(
                "En {}, se usa [\"{}\"], que podría ser el mismo nombre. Cámbialo antes para poder renombrar con seguridad",
                place, name
            )));
        }
    }
    Ok(())
}

fn find_edits(
    programs: &[Rc<Analysis>],
    targets: &HashSet<Place>,
    old: &str,
    new: &str,
) -> Result<BTreeMap<PathBuf, Vec<Edit>>, Refusal> {
    let mut out: BTreeMap<PathBuf, Vec<Edit>> = BTreeMap::new();
    for program in programs {
        for (number, _) in program.programs() {
            let Some(file) = program.file(number) else {
                continue;
            };
            if out.contains_key(&file.path) {
                continue;
            }
            let short = program.shorthands(number);
            let mut edits = Vec::new();
            for u in program.uses().filter(|u| u.file == number) {
                let place = u.target.and_then(|t| program.place(t));
                if !place.is_some_and(|p| targets.contains(&p)) {
                    continue;
                }
                if short.fixed.contains(&u.range.start) {
                    return Err(Refusal::because(format!(
                        "'{}' también es el nombre del campo que se lee del mapa. Sepáralos antes: fijo {} = mapa.{}",
                        old, new, old
                    )));
                }
                let key = if short.keyed.contains(&u.range.start) {
                    format!("{}: ", old)
                } else {
                    String::new()
                };
                edits.push(Edit {
                    start: u.range.start,
                    end: u.range.end,
                    name_at: key.len(),
                    text: key + new,
                });
            }
            if !edits.is_empty() {
                edits.sort_by_key(|e| e.start);
                out.insert(file.path.clone(), edits);
            }
        }
    }
    Ok(out)
}

/// An error that was not there before the change.
fn new_error<'a>(before: &Analysis, after: &'a Analysis) -> Option<&'a Diagnostic> {
    let real = |a: &'a Analysis| a.errors.iter().filter(|d| !d.message.starts_with("[strict]"));
    let known: Vec<&str> = before
        .errors
        .iter()
        .filter(|d| !d.message.starts_with("[strict]"))
        .map(|d| d.message.as_str())
        .collect();
    if real(after).count() <= known.len() {
        return None;
    }
    real(after)
        .find(|d| !known.contains(&d.message.as_str()))
        .or_else(|| real(after).next_back())
}
