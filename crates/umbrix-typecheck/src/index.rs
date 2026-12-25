//! What the editor needs to know about a program, noted while its types are checked.

use crate::{ContractInfo, ShapeInfo, Signature, Symbol, TypeChecker, VariantInfo};
use umbrix_ast::{Span, Type};

/// A name used in the program.
#[derive(Debug, Clone)]
pub struct Reference {
    pub span: Span,
    pub name: String,
    /// `accion sumar(a: int, b: int) -> int`, `fijo total: float`...
    pub description: String,
    /// Where it is declared, unless it is part of the runtime.
    pub declared: Option<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Constant,
    Variable,
    Parameter,
    Action,
    Shape,
    Contract,
    Options,
    Field,
    Method,
    Option,
}

#[derive(Debug, Clone)]
pub struct Declaration {
    pub kind: Kind,
    pub name: String,
    pub description: String,
    /// The statement that declares it, or the name itself. When it is a statement, the name
    /// is the first one inside it that is written like this.
    pub at: Span,
}

/// The names an object offers after a dot.
#[derive(Debug, Clone)]
pub struct Members {
    /// Where the object ends, dot included.
    pub span: Span,
    pub names: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct Index {
    pub references: Vec<Reference>,
    /// Fields named before a colon, as in `Punto { x: 1 }`. The span is the one of the value.
    pub keys: Vec<Reference>,
    pub declarations: Vec<Declaration>,
    /// Variables, actions and options that any file of the program can use.
    pub globals: Vec<Declaration>,
    /// Shapes, contracts and sets of options.
    pub types: Vec<Declaration>,
    pub members: Vec<Members>,
    /// Fields read from values of unknown type.
    pub loose: Vec<(String, Span)>,
    /// Methods of shapes and the ones of their contracts that they fulfill.
    pub fulfills: Vec<(Span, Span)>,
}

impl Index {
    pub(crate) fn add(&mut self, other: Index) {
        self.references.extend(other.references);
        self.keys.extend(other.keys);
        self.declarations.extend(other.declarations);
        self.members.extend(other.members);
        self.loose.extend(other.loose);
        self.fulfills.extend(other.fulfills);
    }
}

/// Where `field` is, in an expression that ends with it.
pub(crate) fn place_of(field: &str, span: Span) -> Span {
    let mut place = span;
    place.start = span.end.saturating_sub(field.len());
    place.col += place.start.saturating_sub(span.start);
    place
}

fn describe_params(params: &[Type], sig: &Signature) -> String {
    let params: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, ty)| {
            let optional = if sig.has_default.get(i) == Some(&true) {
                " = ..."
            } else {
                ""
            };
            match sig.names.get(i) {
                Some(n) if *ty == Type::Any => format!("{}{}", n, optional),
                Some(n) => format!("{}: {}{}", n, ty, optional),
                None => ty.to_string(),
            }
        })
        .collect();
    params.join(", ")
}

/// `accion sumar(a: int, b: int) -> int`
pub(crate) fn describe(
    name: &str,
    ty: &Type,
    signature: Option<&Signature>,
    mutable: bool,
) -> String {
    match (ty, signature) {
        (Type::Act { params, ret, .. }, Some(sig)) => {
            let generics = if sig.generics.is_empty() {
                String::new()
            } else {
                format!("<{}>", sig.generics.join(", "))
            };
            let ret = match &**ret {
                Type::Any => String::new(),
                ret => format!(" -> {}", ret),
            };
            let params = describe_params(params, sig);
            format!("accion {}{}({}){}", name, generics, params, ret)
        }
        (Type::Enum(set), _) => format!("opciones {}", set),
        _ => format!("{} {}: {}", if mutable { "dato" } else { "fijo" }, name, ty),
    }
}

fn describe_variant(v: &VariantInfo) -> String {
    if v.fields.is_empty() {
        return v.name.clone();
    }
    let types: Vec<Type> = v.fields.iter().map(|(_, t)| t.clone()).collect();
    format!("{}({})", v.name, describe_params(&types, &v.signature))
}

impl TypeChecker {
    pub(crate) fn note(
        &mut self,
        span: Span,
        name: &str,
        description: impl FnOnce() -> String,
        at: Span,
    ) {
        if let Some(index) = &mut self.index {
            index.references.push(Reference {
                span,
                name: name.to_string(),
                description: description(),
                declared: (at.line > 0).then_some(at),
            });
        }
    }

    pub(crate) fn note_symbol(&mut self, span: Span, name: &str, sym: &Symbol) {
        if self.index.is_some() {
            let text = self.describe_symbol(name, sym);
            self.note(span, name, || text, sym.at);
        }
    }

    /// Notes the field written before `value`.
    pub(crate) fn note_key(&mut self, value: Span, name: &str, shape: &str, ty: &Type, at: Span) {
        if let Some(index) = &mut self.index {
            index.keys.push(Reference {
                span: value,
                name: name.to_string(),
                description: format!("{}.{}: {}", shape, name, ty),
                declared: (at.line > 0).then_some(at),
            });
        }
    }

    pub(crate) fn note_declaration(
        &mut self,
        kind: Kind,
        name: &str,
        at: Span,
        description: impl FnOnce() -> String,
    ) {
        if let Some(index) = &mut self.index {
            index.declarations.push(Declaration {
                kind,
                name: name.to_string(),
                description: description(),
                at,
            });
        }
    }

    pub(crate) fn note_variable(&mut self, kind: Kind, name: &str, sym: &Symbol) {
        if self.index.is_some() {
            let text = self.describe_symbol(name, sym);
            self.note_declaration(kind, name, sym.at, || text);
        }
    }

    pub(crate) fn note_loose(&mut self, field: &str, span: Span) {
        if let Some(index) = &mut self.index {
            index.loose.push((field.to_string(), place_of(field, span)));
        }
    }

    /// Notes what can be written after a dot.
    pub(crate) fn offer(
        &mut self,
        span: Span,
        field: &str,
        names: impl FnOnce() -> Vec<(String, String)>,
    ) {
        if let Some(index) = &mut self.index {
            let mut before = span;
            before.end = span.end.saturating_sub(field.len());
            index.members.push(Members {
                span: before,
                names: names(),
            });
        }
    }

    pub(crate) fn describe_symbol(&self, name: &str, sym: &Symbol) -> String {
        match &sym.ty {
            Type::Enum(set) => self.describe_options(set),
            ty => describe(name, ty, sym.signature.as_ref(), sym.mutable),
        }
    }

    fn describe_options(&self, set: &str) -> String {
        let variants: Vec<String> = self
            .enums
            .get(set)
            .into_iter()
            .flatten()
            .map(describe_variant)
            .collect();
        format!("opciones {} {{ {} }}", set, variants.join(", "))
    }

    /// What every file can use, once the program has been checked.
    pub(crate) fn note_globals(&mut self) {
        let members = |names: &[(String, crate::Member)]| -> String {
            names
                .iter()
                .map(|(n, m)| {
                    let text = describe(n, &m.ty, m.signature.as_ref(), false);
                    format!("    {}\n", text.strip_prefix("fijo ").unwrap_or(&text))
                })
                .collect()
        };
        let shape = |name: &String, info: &ShapeInfo| {
            let contracts = if info.contracts.is_empty() {
                String::new()
            } else {
                format!(": {}", info.contracts.join(", "))
            };
            let body = members(&info.members);
            format!("estructura {}{} {{\n{}}}", name, contracts, body)
        };
        let contract = |name: &String, info: &ContractInfo| {
            format!("contrato {} {{\n{}}}", name, members(&info.methods))
        };
        let entry = |kind, name: &String, description, at| Declaration {
            kind,
            name: name.clone(),
            description,
            at,
        };
        let mut types: Vec<Declaration> = self
            .shapes
            .iter()
            .map(|(n, info)| entry(Kind::Shape, n, shape(n, info), info.at))
            .chain(
                self.contracts
                    .iter()
                    .map(|(n, info)| entry(Kind::Contract, n, contract(n, info), info.at)),
            )
            .collect();
        let mut globals = Vec::new();
        for (name, sym) in self.scopes.iter().take(1).flatten() {
            let kind = match (&sym.ty, &sym.signature) {
                // The runtime has its own catalogue.
                _ if sym.at.line == 0 => continue,
                (Type::Enum(_), _) => Kind::Options,
                (Type::Act { .. }, Some(_)) => Kind::Action,
                _ if sym.mutable => Kind::Variable,
                _ => Kind::Constant,
            };
            let found = entry(kind, name, self.describe_symbol(name, sym), sym.at);
            if kind == Kind::Options {
                types.push(found.clone());
            }
            globals.push(found);
        }
        for list in [&mut types, &mut globals] {
            list.sort_by(|a, b| a.name.cmp(&b.name));
        }
        if let Some(index) = &mut self.index {
            index.types = types;
            index.globals = globals;
        }
    }
}
