//! What the audit knows about a value: where its data came from and what it is safe for.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use umbrix_ast::Span;

/// Places where a value can no longer do harm, one bit for each.
pub type Safe = u16;
pub const HTML: Safe = 1;
pub const SQL: Safe = 1 << 1;
pub const PATH: Safe = 1 << 2;
pub const CODE: Safe = 1 << 3;
pub const SHELL: Safe = 1 << 4;
pub const GO: Safe = 1 << 5;
/// As the whole address of an attribute like `href`.
pub const LINK: Safe = 1 << 6;
pub const PATTERN: Safe = 1 << 7;
/// Kept as it is, when it is a password.
pub const KEPT: Safe = 1 << 8;
pub const FETCH: Safe = 1 << 9;
pub const OPTION: Safe = 1 << 10;
/// Inside a `<script>`.
pub const SCRIPT: Safe = 1 << 11;
pub const HEADER: Safe = 1 << 12;
pub const EVERYWHERE: Safe = (1 << 13) - 1;

/// Longest way that is told, and most origins kept for a value.
const MAX_STEPS: usize = 8;
const MAX_ORIGINS: usize = 8;

/// Who wrote the data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// Anyone that can reach the server.
    Visitor,
    /// The answer of another site.
    Internet,
    /// A database or a file, where data of visitors may have ended.
    Saved,
    /// Whoever runs the program.
    Local,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Root {
    Source(Source),
    /// What the action number `act` receives as its parameter `index`, or the field of it
    /// at `path`. The ones that call it know what it is.
    Param {
        act: usize,
        index: usize,
        path: Vec<String>,
    },
}

/// One stop in the way of the data.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub at: Span,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Origin {
    pub root: Root,
    pub safe: Safe,
    pub is_password: bool,
    /// Why being escaped was not enough.
    pub note: Option<&'static str>,
    pub steps: Rc<Vec<Step>>,
}

impl Origin {
    pub fn new(root: Root, at: Span, what: impl Into<String>) -> Self {
        Self {
            root,
            safe: 0,
            is_password: false,
            note: None,
            steps: Rc::new(vec![Step { at, what: what.into() }]),
        }
    }

    pub fn param(act: usize, index: usize) -> Self {
        Self {
            root: Root::Param { act, index, path: Vec::new() },
            safe: 0,
            is_password: false,
            note: None,
            steps: Rc::default(),
        }
    }

    pub fn step(&self, at: Span, what: impl Into<String>) -> Self {
        let mut out = self.clone();
        let step = Step { at, what: what.into() };
        if out.steps.len() < MAX_STEPS && out.steps.last() != Some(&step) {
            Rc::make_mut(&mut out.steps).push(step);
        }
        out
    }

    /// The same data, whatever the way it took.
    fn is_like(&self, other: &Self) -> bool {
        self.root == other.root && self.safe == other.safe && self.is_password == other.is_password
    }
}

/// What a value is, when it matters.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Kind {
    #[default]
    Other,
    /// The `Consulta` of `sql"..."`.
    Query,
    /// The `Comando` of `comando"..."`.
    Command,
    /// A table of std/tabla, or a search on it.
    Table,
}

/// Takes the place of each value in `Value::text`.
pub const HOLE: char = '\u{1}';

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Value {
    pub origins: Vec<Origin>,
    /// The ones that are known of a map or a shape.
    pub fields: BTreeMap<String, Value>,
    pub kind: Kind,
    /// Its fixed text, with a `HOLE` for each value that it has inside.
    pub text: Option<String>,
}

impl Value {
    pub fn literal(text: &str) -> Self {
        Self { text: Some(text.into()), ..Self::default() }
    }

    pub fn of(origin: Origin) -> Self {
        Self { origins: vec![origin], ..Self::default() }
    }

    pub fn is_clean(&self) -> bool {
        self.origins.is_empty() && self.fields.values().all(Self::is_clean)
    }

    /// Everything it has, also in its fields.
    pub fn all(&self) -> Vec<Origin> {
        let mut out = Vec::new();
        self.collect(&mut out, 0);
        out
    }

    fn collect(&self, out: &mut Vec<Origin>, depth: usize) {
        self.origins.iter().for_each(|o| add(out, o.clone()));
        if depth < 6 {
            self.fields.values().for_each(|f| f.collect(out, depth + 1));
        }
    }

    /// One or the other. A field that only one of them names may also be in the other, as in
    /// `json.parse(texto) ?? { codigo: "" }`.
    pub fn join(&mut self, other: &Value) {
        let names: BTreeSet<&String> = self.fields.keys().chain(other.fields.keys()).collect();
        let fields = names.into_iter().map(|n| {
            let mut both = self.field(n);
            if let Some(theirs) = other.fields.get(n) {
                both.join(theirs);
            } else {
                other.field(n).origins.into_iter().for_each(|o| add(&mut both.origins, o));
            }
            (n.clone(), both)
        });
        self.fields = fields.collect();
        other.origins.iter().for_each(|o| add(&mut self.origins, o.clone()));
        if self.kind == Kind::Other {
            self.kind = other.kind;
        }
        if self.text.is_none() {
            self.text = other.text.clone();
        }
    }

    /// Adds what a spread brings: `{ ...otro, x: 1 }`.
    pub fn absorb(&mut self, other: Value) {
        other.origins.into_iter().for_each(|o| add(&mut self.origins, o));
        self.fields.extend(other.fields);
    }

    pub fn joined(mut self, other: &Value) -> Self {
        self.join(other);
        self
    }

    /// The same data in a value of another form.
    pub fn flat(&self) -> Self {
        Self { origins: self.all(), ..Self::default() }
    }

    pub fn map(&self, change: &dyn Fn(&Origin) -> Origin) -> Self {
        Self {
            origins: self.origins.iter().map(change).collect(),
            fields: self.fields.iter().map(|(k, v)| (k.clone(), v.map(change))).collect(),
            ..self.clone()
        }
    }

    pub fn safe_for(&self, place: Safe) -> Self {
        self.map(&|o| Origin { safe: o.safe | place, ..o.clone() })
    }

    pub fn step(&self, at: Span, what: &str) -> Self {
        if self.is_clean() {
            return self.clone();
        }
        self.map(&|o| o.step(at, what))
    }

    /// `valor.campo` or `valor["campo"]`.
    pub fn field(&self, name: &str) -> Self {
        if let Some(known) = self.fields.get(name) {
            return known.clone();
        }
        let is_password = is_password_name(name);
        let inside = |o: &Origin| {
            let mut o = o.clone();
            o.is_password |= is_password;
            if let Root::Param { path, .. } = &mut o.root {
                if path.len() < 3 {
                    path.push(name.into());
                }
            }
            o
        };
        Self {
            origins: self.origins.iter().map(inside).collect(),
            kind: self.kind,
            ..Self::default()
        }
    }
}

fn add(origins: &mut Vec<Origin>, new: Origin) {
    if origins.len() < MAX_ORIGINS && !origins.iter().any(|o| o.is_like(&new)) {
        origins.push(new);
    }
}

pub fn is_password_name(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "clave" | "contraseña" | "contrasena" | "password" | "pass" | "passwd"
    )
}
