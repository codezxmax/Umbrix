//! Handle to a function of the native catalogue: a number, so copying and comparing it
//! costs nothing.

use std::collections::HashMap;
use std::sync::OnceLock;
use umbrix_ast::natives::NATIVES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Native(u16);

/// Natives short and frequent enough to run without packing their arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hot {
    Len,
    Push,
    Text,
    Int,
    Float,
    CharCode,
    FromCode,
    Slice,
    Contains,
    StartsWith,
    Sqrt,
    Abs,
    Floor,
    /// Any of the module `tensor`.
    Tensor,
    /// Any other one.
    No,
}

struct Entry {
    full_name: String,
    hot: Hot,
}

fn table() -> &'static [Entry] {
    static TABLE: OnceLock<Vec<Entry>> = OnceLock::new();
    TABLE.get_or_init(|| {
        NATIVES
            .iter()
            .map(|n| {
                let full_name = if n.module.is_empty() {
                    n.name.to_string()
                } else {
                    format!("{}.{}", n.module, n.name)
                };
                let hot = match full_name.as_str() {
                    "len" => Hot::Len,
                    "push" => Hot::Push,
                    "text" => Hot::Text,
                    "int" => Hot::Int,
                    "float" => Hot::Float,
                    "char_code" => Hot::CharCode,
                    "from_code" => Hot::FromCode,
                    "slice" => Hot::Slice,
                    "contains" => Hot::Contains,
                    "starts_with" => Hot::StartsWith,
                    "math.sqrt" => Hot::Sqrt,
                    "math.abs" => Hot::Abs,
                    "math.floor" => Hot::Floor,
                    _ if n.module == "tensor" => Hot::Tensor,
                    _ => Hot::No,
                };
                Entry { full_name, hot }
            })
            .collect()
    })
}

impl Native {
    /// The native at a position of the catalogue.
    pub fn at(index: usize) -> Self {
        Self(index as u16)
    }

    /// The native called like that, as in `math.sqrt`.
    pub fn named(full_name: &str) -> Option<Self> {
        let at = table().iter().position(|e| e.full_name == full_name)?;
        Some(Self::at(at))
    }

    /// Its position in the catalogue.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// The function of `tensor` called like that.
    pub fn of_tensors(name: &str) -> Option<Self> {
        static FOUND: OnceLock<HashMap<&str, Native>> = OnceLock::new();
        let all = FOUND.get_or_init(|| {
            let numbered = (0..).map(Self::at).zip(NATIVES);
            let ours = numbered.filter(|(_, n)| n.module == "tensor");
            ours.map(|(native, n)| (n.name, native)).collect()
        });
        all.get(name).copied()
    }

    /// Without its module.
    pub fn name(self) -> &'static str {
        NATIVES[self.0 as usize].name
    }

    /// `len` or `math.sqrt`.
    pub fn full_name(self) -> &'static str {
        &table()[self.0 as usize].full_name
    }

    /// The most arguments it takes.
    pub fn accepted(self) -> usize {
        match NATIVES[self.0 as usize].ty() {
            umbrix_ast::Type::Act { params, .. } if !NATIVES[self.0 as usize].is_variadic() => params.len(),
            _ => usize::MAX,
        }
    }

    pub fn hot(self) -> Hot {
        table()[self.0 as usize].hot
    }
}
