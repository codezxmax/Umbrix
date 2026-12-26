use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Int,
    Float,
    Bool,
    Text,
    /// Binary data. Reading it is like reading a list of `int`.
    Bytes,
    Void,
    List(Box<Type>),
    /// `map<text, int>`, by the type of its values. Its keys are always texts.
    Map(Box<Type>),
    /// Many numbers in a grid, from the module `tensor`.
    Tensor,
    Shape(String),
    /// `Caja<int>`: a shape or some options with the types they were given.
    Generic {
        name: String,
        args: Vec<Type>,
    },
    Act {
        params: Vec<Type>,
        /// How many of them must be given; the others have a default value.
        required: usize,
        ret: Box<Type>,
    },
    /// The set declared by `opciones Nombre { ... }`. Its members have type `Shape(Nombre)`.
    Enum(String),
    /// `int` or `float`. Only native functions ask for it.
    Number,
    /// `text?`: a text or `nulo`.
    Optional(Box<Type>),
    Any,
}

impl Type {
    /// `map`, with values of any kind.
    pub fn any_map() -> Self {
        Type::Map(Box::new(Type::Any))
    }

    /// The name of a declared type, and what it was given between `<` and `>`.
    pub fn named(&self) -> Option<(&str, &[Type])> {
        match self {
            Type::Shape(name) => Some((name, &[])),
            Type::Generic { name, args } => Some((name, args)),
            _ => None,
        }
    }

    pub fn is_compatible_with(&self, expected: &Type) -> bool {
        if self == expected {
            return true;
        }
        if matches!(self, Type::Any) || matches!(expected, Type::Any) {
            return true;
        }
        match (self, expected) {
            (Type::List(a), Type::List(b)) => a.is_compatible_with(b),
            (Type::Bytes, Type::List(b)) => Type::Int.is_compatible_with(b),
            (Type::Generic { .. }, _) | (_, Type::Generic { .. }) => true,
            (Type::Map(a), Type::Map(b)) => a.is_compatible_with(b),
            (Type::Enum(_), Type::Map(_)) => true,
            (Type::Void, Type::Optional(_)) => true,
            (Type::Optional(a), Type::Optional(b)) => a.is_compatible_with(b),
            (a, Type::Optional(b)) => a.is_compatible_with(b),
            (Type::Int | Type::Float, Type::Number) => true,
            (
                Type::Act {
                    params: pa,
                    ret: ra,
                    ..
                },
                Type::Act {
                    params: pb,
                    ret: rb,
                    ..
                },
            ) => {
                pa.len() == pb.len()
                    && pa.iter().zip(pb.iter()).all(|(x, y)| x.is_compatible_with(y))
                    && ra.is_compatible_with(rb)
            }
            _ => false,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Int => write!(f, "int"),
            Type::Float => write!(f, "float"),
            Type::Bool => write!(f, "bool"),
            Type::Text => write!(f, "text"),
            Type::Bytes => write!(f, "bytes"),
            Type::Void => write!(f, "void"),
            Type::List(inner) => write!(f, "[{}]", inner),
            Type::Map(inner) if **inner == Type::Any => write!(f, "map"),
            Type::Map(inner) => write!(f, "map<text, {}>", inner),
            Type::Tensor => write!(f, "tensor"),
            Type::Shape(name) => write!(f, "{}", name),
            Type::Generic { name, args } => {
                let a: Vec<String> = args.iter().map(|t| t.to_string()).collect();
                write!(f, "{}<{}>", name, a.join(", "))
            }
            Type::Number => write!(f, "número"),
            Type::Optional(inner) => write!(f, "{}?", inner),
            Type::Enum(name) => write!(f, "opciones {}", name),
            Type::Act { params, ret, .. } => {
                let p: Vec<String> = params.iter().map(|t| t.to_string()).collect();
                write!(f, "act({}) -> {}", p.join(", "), ret)
            }
            Type::Any => write!(f, "any"),
        }
    }
}
