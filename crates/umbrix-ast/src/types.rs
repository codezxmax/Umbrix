use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Int,
    Float,
    Bool,
    Text,
    Void,
    List(Box<Type>),
    Map,
    Shape(String),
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
    pub fn is_compatible_with(&self, expected: &Type) -> bool {
        if self == expected {
            return true;
        }
        if matches!(self, Type::Any) || matches!(expected, Type::Any) {
            return true;
        }
        match (self, expected) {
            (Type::List(a), Type::List(b)) => a.is_compatible_with(b),
            (Type::Generic { .. }, _) | (_, Type::Generic { .. }) => true,
            (Type::Enum(_), Type::Map) => true,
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
            Type::Void => write!(f, "void"),
            Type::List(inner) => write!(f, "[{}]", inner),
            Type::Map => write!(f, "map"),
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
