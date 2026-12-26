//! How the values of a program are represented in Rust.

use super::infer::{kind::*, Ty};

/// The Rust type of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repr {
    Int,
    Float,
    Bool,
    Text,
    List,
    Map,
    Shape,
    /// Any `Value`, when nothing better is certain.
    Any,
    /// Only for what an action gives when it gives nothing.
    Nothing,
}

impl Repr {
    pub fn of(ty: &Ty) -> Self {
        match ty.kinds {
            INT => Self::Int,
            FLOAT => Self::Float,
            BOOL => Self::Bool,
            TEXT => Self::Text,
            LIST => Self::List,
            MAP => Self::Map,
            SHAPE => Self::Shape,
            _ => Self::Any,
        }
    }

    /// For what an action gives.
    pub fn of_result(ty: &Ty) -> Self {
        match ty.kinds {
            0 | VOID => Self::Nothing,
            _ => Self::of(ty),
        }
    }

    pub fn rust(self) -> &'static str {
        match self {
            Self::Int => "i64",
            Self::Float => "f64",
            Self::Bool => "bool",
            Self::Text => "Text",
            Self::List => "List",
            Self::Map => "Map",
            Self::Shape => "Shape",
            Self::Any => "Value",
            Self::Nothing => "()",
        }
    }

    /// Copied instead of shared.
    pub fn is_plain(self) -> bool {
        matches!(self, Self::Int | Self::Float | Self::Bool | Self::Nothing)
    }

    /// As the parameter of an action: whoever calls it keeps the value alive.
    pub fn param(self) -> String {
        let by = if self.is_plain() { "" } else { "&" };
        format!("{by}{}", self.rust())
    }
}

/// What the text of a value stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Form {
    /// Something just made, that whoever uses it can keep. Used once at most.
    Fresh,
    /// A variable, which must keep its value.
    Variable,
    /// A reference.
    Borrowed,
}

/// A value already worked out: its text can be written anywhere in the same statement.
#[derive(Debug, Clone)]
pub struct Val {
    code: String,
    pub repr: Repr,
    form: Form,
}

impl Val {
    pub fn fresh(code: impl Into<String>, repr: Repr) -> Self {
        Self {
            code: code.into(),
            repr,
            form: Form::Fresh,
        }
    }

    pub fn variable(code: impl Into<String>, repr: Repr) -> Self {
        Self {
            code: code.into(),
            repr,
            form: Form::Variable,
        }
    }

    pub fn borrowed(code: impl Into<String>, repr: Repr) -> Self {
        Self {
            code: code.into(),
            repr,
            form: if repr.is_plain() { Form::Variable } else { Form::Borrowed },
        }
    }

    /// An expression with the value itself, of a type.
    pub fn owned(&self, repr: Repr) -> String {
        let code = &self.code;
        if self.repr == repr {
            return match self.form {
                _ if repr.is_plain() => code.clone(),
                Form::Fresh => code.clone(),
                Form::Variable | Form::Borrowed => format!("{code}.clone()"),
            };
        }
        match (self.repr, repr) {
            (Repr::Nothing, Repr::Any) => format!("{{ {code}; Value::Void }}"),
            // It never gets there: the action called does not end.
            (Repr::Nothing, _) => format!("{{ {code}; never() }}"),
            (_, Repr::Nothing) => format!("{{ {code}; }}"),
            (_, Repr::Any) => format!("Value::{:?}({})", self.repr, self.owned(self.repr)),
            (Repr::Any, _) => match self.form {
                Form::Fresh => format!("<{}>::take({code})", repr.rust()),
                Form::Variable => format!("<{}>::of(&{code})", repr.rust()),
                Form::Borrowed => format!("<{}>::of({code})", repr.rust()),
            },
            // Two certain types that differ: that part of the program cannot run.
            _ => format!("<{}>::take({})", repr.rust(), self.owned(Repr::Any)),
        }
    }

    /// An expression with a reference to the value, or the value if it is copied.
    pub fn lent(&self, repr: Repr) -> String {
        if repr.is_plain() {
            return self.owned(repr);
        }
        self.by_ref(repr)
    }

    /// An expression with a reference to the value.
    pub fn by_ref(&self, repr: Repr) -> String {
        if self.repr == repr {
            return match self.form {
                Form::Borrowed => self.code.clone(),
                _ => format!("&{}", self.code),
            };
        }
        format!("&{}", self.owned(repr))
    }

    /// The text of the value, for the methods of its type.
    pub fn raw(&self) -> &str {
        &self.code
    }

    /// The same value, to use it more than once.
    pub fn shared(&self) -> Self {
        let mut out = self.clone();
        if out.form == Form::Fresh {
            out.form = Form::Variable;
        }
        out
    }
}
