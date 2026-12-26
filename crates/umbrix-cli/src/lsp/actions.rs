//! Fixes for the errors that say what was meant.

use super::analysis::{is_name, Analysis, SourceFile};
use super::completion::import_edit;
use super::json::{self, Json};
use super::navigation::is_foreign;
use super::text::path_to_uri;
use super::{canonical, guarded, library, Answer, Server, Spot};
use crate::answers::Remedy;
use std::ops::Range;
use std::path::Path;
use umbrix_ast::Diagnostic;
use umbrix_eval::modules::{plain_name, Sources};
use umbrix_eval::Value;
use umbrix_lexer::{Token, TokenKind};

/// The last text between single quotes.
fn last_quoted(text: &str) -> Option<&str> {
    let end = text.rfind('\'')?;
    let start = text[..end].rfind('\'')? + 1;
    Some(&text[start..end])
}

/// The name that an error complains about.
fn wrong_name<'a>(file: &'a SourceFile, d: &Diagnostic, message: &str) -> Option<&'a Token> {
    let quoted = last_quoted(message)?;
    let name = quoted.rsplit('.').next()?;
    let tokens = file.tokens();
    // `Punto { nombr: 1 }` is reported at the value.
    let value = tokens.partition_point(|t| t.span.start < d.span.start);
    if let [.., key, colon] = &tokens[..value] {
        if colon.kind == TokenKind::Colon && is_name(key, name) {
            return Some(key);
        }
    }
    let same = || tokens.iter().filter(|t| is_name(t, name));
    let is_member = message.contains("no tiene") || quoted.contains('.');
    let mut inside = same().filter(|t| t.span.start >= d.span.start && t.span.end <= d.span.end);
    let found = if is_member { inside.next_back() } else { inside.next() };
    found.or_else(|| {
        same().min_by_key(|t| {
            let before = d.span.start.saturating_sub(t.span.end);
            before.max(t.span.start.saturating_sub(d.span.end))
        })
    })
}

struct Fix {
    title: String,
    uri: String,
    edits: Vec<Value>,
}

/// The changes that would correct each error, for tools that do not use the protocol.
pub fn remedies(found: &[Diagnostic], sources: &Sources) -> Vec<Vec<Remedy>> {
    let mut server = Server::default();
    let mut out = Vec::new();
    for d in found {
        // An error of an imported file is corrected there, as if it was the open one.
        let known = sources.get(d.span.file).filter(|(name, _)| !name.starts_with('<'));
        let Some((name, text)) = known else {
            out.push(Vec::new());
            continue;
        };
        let uri = path_to_uri(&canonical(Path::new(name)).to_string_lossy());
        if !server.documents.contains_key(&uri) {
            server.open(&json::object([
                ("uri", json::text(&uri)),
                ("text", json::text(text)),
            ]));
        }
        let mut own = d.clone();
        own.span.file = 0;
        let fixes = guarded(|| {
            let mut fixes: Vec<Fix> = Vec::new();
            if let Some(analysis) = server.analysis(&uri) {
                let spot = Spot {
                    uri: uri.clone(),
                    offset: own.span.start,
                    analysis,
                };
                server.fixes_for(&spot, &own, &mut fixes);
            }
            Ok(fixes)
        });
        let analysis = server.analysis(&uri);
        let remedy = |f: Fix| {
            let analysis = analysis.as_ref()?;
            let file = analysis.files.iter().find(|x| server.uri_of(&x.path) == f.uri)?;
            let edits = f.edits.iter().map(|e| {
                let range = e.at("range");
                let start = file.source.read_position(&range.at("start"));
                let end = file.source.read_position(&range.at("end"));
                (start..end, e.text_at("newText").unwrap_or_default())
            });
            Some(Remedy {
                title: f.title,
                file: if f.uri == uri {
                    name.to_string()
                } else {
                    file.path.to_string_lossy().into_owned()
                },
                edits: edits.collect(),
                source: file.source.clone(),
            })
        };
        out.push(fixes.unwrap_or_default().into_iter().filter_map(remedy).collect());
    }
    out
}

impl Server {
    pub fn code_actions(&mut self, spot: &Spot, range: &Value) -> Answer {
        let analysis = &spot.analysis;
        let main = analysis.main();
        let start = main.source.read_position(&range.at("start"));
        let end = main.source.read_position(&range.at("end")).max(start);
        let mut fixes: Vec<Fix> = Vec::new();
        for d in analysis.errors.iter().filter(|d| d.span.file == 0) {
            if d.span.start <= end && start <= d.span.end.max(d.span.start) {
                self.fixes_for(spot, d, &mut fixes);
            }
        }
        let mut seen = Vec::new();
        fixes.retain(|f| {
            let key = (f.title.clone(), json::write(&json::list(f.edits.clone())));
            let is_new = !seen.contains(&key);
            seen.push(key);
            is_new
        });
        let only = fixes.len() == 1;
        Ok(json::list(fixes.into_iter().map(|f| {
            let changes = json::object([(f.uri.as_str(), json::list(f.edits))]);
            json::object([
                ("title", json::text(f.title)),
                ("kind", json::text("quickfix")),
                ("isPreferred", Value::Bool(only)),
                ("edit", json::object([("changes", changes)])),
            ])
        })))
    }

    fn fixes_for(&self, spot: &Spot, d: &Diagnostic, out: &mut Vec<Fix>) {
        let analysis: &Analysis = &spot.analysis;
        let main = analysis.main();
        let message = plain_name(&d.message);
        let hint = plain_name(d.hint.as_deref().unwrap_or_default());
        let replace = |file: &SourceFile, range: Range<usize>, text: &str| {
            json::object([
                ("range", file.source.write_range(range.start, range.end)),
                ("newText", json::text(text)),
            ])
        };
        let mut fix = |title: String, uri: String, edit: Value| {
            out.push(Fix {
                title,
                uri,
                edits: vec![edit],
            })
        };
        let here = || spot.uri.clone();

        if let Some(known) = &d.fix {
            let edit = replace(main, known.start..known.end, &known.text);
            fix(known.title.clone(), here(), edit);
            return;
        }
        let meant = hint.starts_with("¿Quisiste decir '") || hint.contains("se escribe '");
        if let (true, Some(right)) = (meant, last_quoted(&hint)) {
            // `[text]` and the like replace the name just the same.
            if let Some(wrong) = wrong_name(main, d, &message) {
                let range = wrong.span.start..wrong.span.end;
                let title = format!("Cambiar por '{}'", right);
                fix(title, here(), replace(main, range, right));
            }
        }
        if hint.contains("'&&'") {
            let title = "Cambiar por '&&'".to_string();
            fix(title, here(), replace(main, d.span.start..d.span.end, "&&"));
        }
        if let Some(name) = message
            .strip_prefix("Identificador no definido '")
            .and_then(|m| m.strip_suffix('\''))
        {
            let library = self.library.get_or_init(library::read);
            let with = library
                .iter()
                .filter(|m| m.actions.iter().any(|a| a.name == name));
            for module in with {
                let title = format!("Agregar: usar \"{}\"", module.path);
                fix(title, here(), import_edit(analysis, &module.path));
            }
        }

        // `fijo` and `dato` in place of the other, where the variable is declared.
        let wanted = if message.contains("porque fue definida con 'fijo'") {
            Some((TokenKind::Def, "dato", "Permitir cambios: declararla con 'dato'"))
        } else if message.contains("pero nunca se modifica") {
            Some((TokenKind::Var, "fijo", "Declararla con 'fijo'"))
        } else {
            None
        };
        if let Some((old, word, title)) = wanted {
            let declared = match analysis.use_at(d.span.start).and_then(|u| u.target) {
                Some(target) => Some(target),
                // The strict warnings are at the declaration, which starts with the word.
                None => Some((0, d.span.start)),
            };
            let place = declared.and_then(|(number, start)| {
                let file = analysis.file(number).filter(|f| !is_foreign(f))?;
                let tokens = file.tokens();
                let i = tokens.partition_point(|t| t.span.start <= start);
                let word = tokens[..i].iter().rev().take(20).find(|t| t.kind == old)?;
                Some((file, word.span.start..word.span.end))
            });
            if let Some((file, range)) = place {
                fix(title.to_string(), self.uri_of(&file.path), replace(file, range, word));
            }
        }

        if message.contains("Variable no utilizada") {
            let name = last_quoted(&message).unwrap_or_default();
            let short = analysis.shorthands(0);
            if let Some((_, start)) = analysis.target_of(d.span, name) {
                if !short.fixed.contains(&start) {
                    let key = if short.keyed.contains(&start) {
                        format!("{}: ", name)
                    } else {
                        String::new()
                    };
                    let title = format!("Marcar como no usada: '_{}'", name);
                    let edit = replace(main, start..start + name.len(), &format!("{key}_{name}"));
                    fix(title, here(), edit);
                }
            }
        }
    }
}
