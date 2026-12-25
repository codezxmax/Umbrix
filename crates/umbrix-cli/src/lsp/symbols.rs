//! The outline of a file.

use super::analysis::Analysis;
use super::{json, Answer, Server, Spot};
use umbrix_ast::{Span, Stmt, StmtKind};
use umbrix_eval::modules::plain_name;
use umbrix_eval::Value;

/// Numbers that the protocol gives to each kind.
const METHOD: usize = 6;
const FIELD: usize = 8;
const ENUM: usize = 10;
const INTERFACE: usize = 11;
const FUNCTION: usize = 12;
const VARIABLE: usize = 13;
const CONSTANT: usize = 14;
const ENUM_MEMBER: usize = 22;
const STRUCT: usize = 23;

impl Server {
    pub fn symbols(&mut self, spot: &Spot) -> Answer {
        let analysis = &spot.analysis;
        Ok(json::list(outline(analysis, &analysis.project.main.stmts, true)))
    }
}

fn outline(analysis: &Analysis, stmts: &[Stmt], top: bool) -> Vec<Value> {
    let entry = |name: &str, kind: usize, span: Span, inside: Vec<Value>| {
        let source = &analysis.main().source;
        let name = plain_name(name);
        let (_, start) = analysis.target_of(span, &name)?;
        let item = json::object([
            ("name", json::text(&name)),
            ("kind", json::int(kind)),
            ("range", source.write_range(span.start, span.end)),
            (
                "selectionRange",
                source.write_range(start, start + name.len()),
            ),
        ]);
        if !inside.is_empty() {
            json::set(&item, "children", json::list(inside));
        }
        Some(item)
    };
    let mut out = Vec::new();
    for s in stmts {
        match &s.kind {
            StmtKind::ActDecl { name, body, .. } => {
                let inside = outline(analysis, body, false);
                out.extend(entry(name, FUNCTION, s.span, inside));
            }
            StmtKind::ShapeDecl {
                name,
                fields,
                methods,
                ..
            } => {
                let fields = fields.iter().map(|f| (f.span, &f.name, FIELD));
                let methods = methods.iter().map(|m| (m.span, &m.name, METHOD));
                let mut members: Vec<_> = fields.chain(methods).collect();
                members.sort_by_key(|(span, ..)| span.start);
                let members = members
                    .into_iter()
                    .filter_map(|(span, name, kind)| entry(name, kind, span, Vec::new()));
                let members = members.collect();
                out.extend(entry(name, STRUCT, s.span, members));
            }
            StmtKind::ContractDecl { name, methods } => {
                let methods = methods
                    .iter()
                    .filter_map(|m| entry(&m.name, METHOD, m.span, Vec::new()));
                let methods = methods.collect();
                out.extend(entry(name, INTERFACE, s.span, methods));
            }
            StmtKind::EnumDecl { name, variants, .. } => {
                let variants = variants
                    .iter()
                    .filter_map(|v| entry(&v.name, ENUM_MEMBER, v.span, Vec::new()));
                let variants = variants.collect();
                out.extend(entry(name, ENUM, s.span, variants));
            }
            StmtKind::Binding { name, mutable, .. } if top => {
                let kind = if *mutable { VARIABLE } else { CONSTANT };
                out.extend(entry(name, kind, s.span, Vec::new()));
            }
            StmtKind::DestructureMap {
                names,
                rest,
                mutable,
                ..
            }
            | StmtKind::DestructureList {
                names,
                rest,
                mutable,
                ..
            } if top => {
                let kind = if *mutable { VARIABLE } else { CONSTANT };
                for name in names.iter().chain(rest) {
                    out.extend(entry(name, kind, s.span, Vec::new()));
                }
            }
            _ => {}
        }
    }
    out
}
