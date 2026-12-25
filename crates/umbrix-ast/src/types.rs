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
    Act {
        params: Vec<Type>,
        ret: Box<Type>,
    },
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
            (
                Type::Act {
                    params: pa,
                    ret: ra,
                },
                Type::Act {
                    params: pb,
                    ret: rb,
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
            Type::Act { params, ret } => {
                let p: Vec<String> = params.iter().map(|t| t.to_string()).collect();
                write!(f, "act({}) -> {}", p.join(", "), ret)
            }
            Type::Any => write!(f, "any"),
        }
    }
}
