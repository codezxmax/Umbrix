//! Catalogue of the functions implemented by the runtime itself.
//!
//! The interpreter registers them from here and the type checker reads their signatures,
//! so a function cannot exist for one and not for the other.

use crate::types::Type;

pub struct Native {
    /// Module it belongs to, or "" for the functions available everywhere.
    pub module: &'static str,
    pub name: &'static str,
    /// Other names for the same function (usually its Spanish form).
    pub aliases: &'static [&'static str],
    /// `"text, int? -> bool"`: a `?` marks optional arguments, which come last, and `...`
    /// accepts any number of them. A constant is written `"= float"`.
    signature: &'static str,
}

impl Native {
    pub fn is_constant(&self) -> bool {
        self.signature.starts_with('=')
    }

    pub fn signature(&self) -> &'static str {
        self.signature
    }

    pub fn is_variadic(&self) -> bool {
        self.signature.starts_with("...")
    }

    pub fn ty(&self) -> Type {
        if let Some(ty) = self.signature.strip_prefix('=') {
            return parse_type(ty);
        }
        let (args, ret) = self
            .signature
            .split_once("->")
            .expect("native signature without '->'");
        let args: Vec<&str> = args
            .split(',')
            .map(str::trim)
            .filter(|a| !a.is_empty() && *a != "...")
            .collect();
        Type::Act {
            required: args.iter().filter(|a| !a.ends_with('?')).count(),
            params: args
                .iter()
                .map(|a| parse_type(a.trim_end_matches('?')))
                .collect(),
            ret: Box::new(parse_type(ret)),
        }
    }
}

fn parse_type(name: &str) -> Type {
    match name.trim() {
        "int" => Type::Int,
        "float" => Type::Float,
        "bool" => Type::Bool,
        "text" => Type::Text,
        "bytes" => Type::Bytes,
        "map" => Type::any_map(),
        "tensor" => Type::Tensor,
        "void" => Type::Void,
        "any" => Type::Any,
        "list" => Type::List(Box::new(Type::Any)),
        "texts" => Type::List(Box::new(Type::Text)),
        "ints" => Type::List(Box::new(Type::Int)),
        "num" => Type::Number,
        other => unreachable!("unknown native type '{}'", other),
    }
}

const fn n(module: &'static str, name: &'static str, signature: &'static str) -> Native {
    Native {
        module,
        name,
        aliases: &[],
        signature,
    }
}

const fn alias(
    name: &'static str,
    aliases: &'static [&'static str],
    signature: &'static str,
) -> Native {
    Native {
        module: "",
        name,
        aliases,
        signature,
    }
}

pub const NATIVES: &[Native] = &[
    n("", "say", "... -> void"),
    n("", "print", "... -> void"),
    n("", "input", "any? -> text"),
    n("", "len", "any -> int"),
    n("", "text", "any -> text"),
    n("", "int", "any -> int"),
    n("", "float", "any -> float"),
    n("", "type_of", "any -> text"),
    n("", "push", "list, any -> void"),
    n("", "pop", "list -> any"),
    n("", "map", "list, any -> list"),
    n("", "filter", "list, any -> list"),
    n("", "sum", "list -> any"),
    n("", "upper", "text -> text"),
    n("", "lower", "text -> text"),
    n("", "reverse", "any -> any"),
    n("", "trim", "text -> text"),
    n("", "split", "text, text -> texts"),
    n("", "join", "list, text -> text"),
    n("", "replace", "text, text, text -> text"),
    n("", "contains", "any, any -> bool"),
    n("", "starts_with", "text, text -> bool"),
    n("", "ends_with", "text, text -> bool"),
    alias("sort", &["ordenar"], "list -> list"),
    alias("sort_by", &["ordenar_por"], "list, any -> list"),
    alias("keys", &["claves"], "any -> texts"),
    alias("values", &["valores"], "any -> list"),
    alias("remove", &["quitar"], "any, any -> any"),
    alias("slice", &["cortar"], "any, int, int? -> any"),
    alias("index_of", &["posicion"], "any, any -> int"),
    alias("fail", &["fallar"], "any -> any"),
    alias("attempt", &["intentar"], "any -> map"),
    alias("wait", &["esperar"], "any -> any"),
    // The names with `__` are written by the parser, for `0..10 paso 2` and `{x:.2}`; a
    // program may have its own `rango` or `formatear`.
    alias("range", &["rango", "__rango"], "int, int, int?, bool? -> ints"),
    alias("format", &["formatear", "__formatear"], "any, text -> text"),
    alias("reduce", &["reducir"], "list, any, any -> any"),
    alias("char_code", &["codigo"], "text -> int"),
    alias("from_code", &["caracter"], "int -> text"),
    n("math", "pi", "= float"),
    n("math", "e", "= float"),
    n("math", "sqrt", "num -> float"),
    n("math", "pow", "num, num -> float"),
    n("math", "abs", "num -> any"),
    n("math", "floor", "num -> int"),
    n("math", "ceil", "num -> int"),
    n("math", "trunc", "num -> int"),
    n("math", "round", "num, int? -> any"),
    n("math", "sin", "num -> float"),
    n("math", "cos", "num -> float"),
    n("math", "tan", "num -> float"),
    n("math", "asin", "num -> float"),
    n("math", "acos", "num -> float"),
    n("math", "atan", "num -> float"),
    n("math", "atan2", "num, num -> float"),
    n("math", "sinh", "num -> float"),
    n("math", "cosh", "num -> float"),
    n("math", "tanh", "num -> float"),
    n("math", "log", "num, num? -> float"),
    n("math", "log10", "num -> float"),
    n("math", "exp", "num -> float"),
    n("math", "min", "num, num -> any"),
    n("math", "max", "num, num -> any"),
    n("math", "random", "-> float"),
    n("math", "random_int", "int, int -> int"),
    n("fs", "read", "text -> text"),
    n("fs", "write", "text, text -> void"),
    n("fs", "append", "text, text -> void"),
    n("fs", "replace", "text, text -> void"),
    n("fs", "exists", "text -> bool"),
    n("fs", "remove", "text -> void"),
    n("fs", "remove_dir", "text, bool? -> void"),
    n("fs", "list", "text -> list"),
    n("fs", "walk", "text -> texts"),
    n("fs", "stat", "text -> map"),
    n("fs", "mkdir", "text -> void"),
    n("fs", "copy", "text, text -> int"),
    n("fs", "rename", "text, text -> void"),
    n("fs", "read_bytes", "text -> ints"),
    n("fs", "write_bytes", "text, list -> void"),
    n("path", "join", "text, text -> text"),
    n("path", "name", "text -> text"),
    n("path", "ext", "text -> text"),
    n("path", "parent", "text -> text"),
    n("json", "stringify", "any -> text"),
    n("json", "parse", "text -> any"),
    n("csv", "parse", "text, text? -> list"),
    n("time", "now", "-> int"),
    n("time", "sleep", "num -> void"),
    n("time", "today", "-> text"),
    n("time", "iso", "-> text"),
    n("time", "clock", "-> text"),
    n("time", "format", "int, text, bool? -> text"),
    n("time", "parse", "text -> int"),
    n("time", "parts", "int, bool? -> map"),
    n("time", "make", "map, bool? -> int"),
    n("crypto", "sha256", "text -> text"),
    n("crypto", "sha256_file", "text -> text"),
    n("crypto", "b64_encode", "text -> text"),
    n("crypto", "b64_decode", "text -> text"),
    n("crypto", "uuid", "-> text"),
    n("crypto", "random_hex", "int -> text"),
    n("crypto", "hash_password", "text -> text"),
    n("crypto", "verify_password", "text, text -> bool"),
    n("regex", "is_match", "text, text -> bool"),
    n("regex", "find_all", "text, text -> texts"),
    n("regex", "replace", "text, text, text -> text"),
    n("regex", "search", "text, text, int? -> any"),
    n("regex", "matches", "text, text -> list"),
    n("regex", "split", "text, text -> texts"),
    n("http", "get", "text, map? -> text"),
    n("http", "post", "text, any, map? -> text"),
    n("http", "put", "text, any, map? -> text"),
    n("http", "patch", "text, any, map? -> text"),
    n("http", "delete", "text, map? -> text"),
    n("http", "request", "text, text, map? -> map"),
    n("http", "stream", "text, text, map, any? -> map"),
    n("http", "serve", "int, any, map? -> void"),
    n("web", "html", "text -> map"),
    n("web", "json", "any -> map"),
    n("web", "text", "text -> map"),
    n("web", "status", "int, any? -> map"),
    n("web", "file", "text -> map"),
    n("web", "sse", "list -> map"),
    n("web", "escape", "any -> text"),
    n("web", "form", "text -> map"),
    n("web", "serve", "int, any, map? -> void"),
    n("web", "send", "any, any -> bool"),
    n("web", "close", "any, int?, text? -> void"),
    n("os", "env", "text -> text"),
    n("os", "args", "-> texts"),
    n("os", "cwd", "-> text"),
    n("os", "name", "-> text"),
    n("os", "exit", "int? -> void"),
    n("os", "notify", "text, text -> void"),
    n("os", "run", "text, list?, text? -> map"),
    n("os", "launch_window", "text, int?, int? -> bool"),
    n("sqlite", "exec", "text, text, list? -> int"),
    n("sqlite", "query", "text, text, list? -> list"),
    n("sqlite", "transaction", "text, any -> any"),
    n("canal", "crear", "int? -> any"),
    n("canal", "enviar", "any, any -> void"),
    n("canal", "recibir", "any, num? -> any"),
    n("canal", "cerrar", "any -> void"),
    n("canal", "turno", "text, any -> any"),
    n("umbrix", "recurso", "text -> text"),
    n("umbrix", "recursos", "-> texts"),
    n("umbrix", "nativas", "-> texts"),
    // `usar python "numpy" como np` is written as a call to this one.
    n("", "__externo", "text, text -> any"),
    // And each action of `externo "libm" { ... }`, as one to this one.
    n("", "__externo_c", "text, text, text, list -> any"),
    n("externo", "modulo", "text, text -> any"),
    n("externo", "codigo", "text, text -> any"),
    n("externo", "valor", "any -> any"),
    n("externo", "tupla", "list -> any"),
    n("externo", "conjunto", "list -> any"),
    n("externo", "fecha", "any -> any"),
    n("externo", "corte", "any, any?, any? -> any"),
    n("externo", "cerrar", "text -> void"),
    n("externo", "texto", "list -> text"),
    n("umbrix", "firma", "any -> map"),
    n("umbrix", "llamar", "any, list, map? -> any"),
    n("umbrix", "identidad", "any -> int"),
    n("bits", "y", "int, int -> int"),
    n("bits", "o", "int, int -> int"),
    n("bits", "xor", "int, int -> int"),
    n("bits", "no", "int -> int"),
    n("bits", "izquierda", "int, int -> int"),
    n("bits", "derecha", "int, int -> int"),
    n("bytes", "nuevo", "int?, int? -> bytes"),
    n("bytes", "de_lista", "list -> bytes"),
    n("bytes", "a_lista", "any -> ints"),
    n("bytes", "de_texto", "text, text? -> bytes"),
    n("bytes", "a_texto", "any, text? -> text"),
    n("bytes", "codificacion", "any -> text"),
    n("bytes", "leer", "text, int?, int? -> bytes"),
    n("bytes", "escribir", "text, any, bool? -> void"),
    n("bytes", "unir", "list -> bytes"),
    n("bytes", "agregar", "bytes, any -> void"),
    n("bytes", "agregar_entero", "bytes, int, int, bool? -> void"),
    n("bytes", "agregar_decimal", "bytes, num, int, bool? -> void"),
    n("bytes", "entero", "any, int, int, bool?, bool? -> int"),
    n("bytes", "decimal", "any, int, int, bool? -> float"),
    n("bytes", "poner", "bytes, int, any -> void"),
    n("bytes", "poner_entero", "bytes, int, int, int, bool? -> void"),
    n("bytes", "buscar", "any, any, int? -> int"),
    n("bytes", "hex", "any -> text"),
    n("bytes", "de_hex", "text -> bytes"),
    n("bytes", "base64", "any, bool? -> text"),
    n("bytes", "de_base64", "text -> bytes"),
    n("bytes", "base32", "any -> text"),
    n("bytes", "de_base32", "text -> bytes"),
    n("bytes", "crc32", "any, int? -> int"),
    n("bytes", "adler32", "any, int? -> int"),
    n("bytes", "sha256", "any -> text"),
    n("bytes", "comprimir", "any, text?, int? -> bytes"),
    n("bytes", "descomprimir", "any, text?, int? -> bytes"),
    n("xml", "trocear", "text, int?, int? -> list"),
    n("imagen", "info", "any -> map"),
    n("imagen", "decodificar", "any, int? -> map"),
    n("imagen", "codificar", "any, int, int, text, num? -> bytes"),
    n("imagen", "redimensionar", "any, int, int, num, num, bool? -> bytes"),
    n("imagen", "recortar", "any, int, int, num, num, num, num -> bytes"),
    n("imagen", "girar", "any, int, int, int -> bytes"),
    n("imagen", "rotar", "any, int, int, num, num, num -> bytes"),
    n("imagen", "color", "any, list -> bytes"),
    n("imagen", "filtro", "any, int, int, list -> bytes"),
    n("imagen", "desenfocar", "any, int, int, num -> bytes"),
    n("imagen", "poligono", "bytes, int, int, list, list -> void"),
    n("imagen", "pegar", "bytes, int, int, any, int, int, num, num, num? -> void"),
    n("imagen", "canales", "any, list -> bytes"),
    n("tensor", "crear", "any, text? -> tensor"),
    n("tensor", "ceros", "any, text? -> tensor"),
    n("tensor", "unos", "any, text? -> tensor"),
    n("tensor", "lleno", "any, num, text? -> tensor"),
    n("tensor", "rango", "num, num, num?, text? -> tensor"),
    n("tensor", "identidad", "int, text? -> tensor"),
    n("tensor", "azar", "any, any?, text? -> tensor"),
    n("tensor", "normal", "any, any?, text? -> tensor"),
    n("tensor", "permutacion", "int, any? -> tensor"),
    n("tensor", "uno_de", "any, int, text? -> tensor"),
    n("tensor", "forma", "any -> ints"),
    n("tensor", "tamano", "any -> int"),
    n("tensor", "precision", "any -> text"),
    n("tensor", "como", "any, text -> tensor"),
    n("tensor", "lista", "any -> any"),
    n("tensor", "enteros", "any -> any"),
    n("tensor", "valor", "any, any? -> float"),
    n("tensor", "exp", "any -> tensor"),
    n("tensor", "log", "any -> tensor"),
    n("tensor", "raiz", "any -> tensor"),
    n("tensor", "abs", "any -> tensor"),
    n("tensor", "seno", "any -> tensor"),
    n("tensor", "coseno", "any -> tensor"),
    n("tensor", "tanh", "any -> tensor"),
    n("tensor", "sigmoide", "any -> tensor"),
    n("tensor", "relu", "any -> tensor"),
    n("tensor", "piso", "any -> tensor"),
    n("tensor", "redondear", "any -> tensor"),
    n("tensor", "signo", "any -> tensor"),
    n("tensor", "potencia", "any, any -> tensor"),
    n("tensor", "mayor", "any, any -> tensor"),
    n("tensor", "mayor_igual", "any, any -> tensor"),
    n("tensor", "menor", "any, any -> tensor"),
    n("tensor", "menor_igual", "any, any -> tensor"),
    n("tensor", "igual", "any, any -> tensor"),
    n("tensor", "distinto", "any, any -> tensor"),
    n("tensor", "recortar", "any, num, num -> tensor"),
    n("tensor", "elegir", "any, any, any -> tensor"),
    n("tensor", "suma", "any, any?, bool? -> any"),
    n("tensor", "media", "any, any?, bool? -> any"),
    n("tensor", "varianza", "any, any?, bool? -> any"),
    n("tensor", "max", "any, any?, bool? -> any"),
    n("tensor", "min", "any, any?, bool? -> any"),
    n("tensor", "posicion_max", "any, any? -> any"),
    n("tensor", "posicion_min", "any, any? -> any"),
    n("tensor", "acumulada", "any, int? -> tensor"),
    n("tensor", "orden", "any, int? -> tensor"),
    n("tensor", "donde", "any -> tensor"),
    n("tensor", "softmax", "any, int? -> tensor"),
    n("tensor", "log_softmax", "any, int? -> tensor"),
    n("tensor", "reformar", "any, any -> tensor"),
    n("tensor", "transponer", "any, any? -> tensor"),
    n("tensor", "unir", "list, int? -> tensor"),
    n("tensor", "apilar", "list, int? -> tensor"),
    n("tensor", "cortar", "any, int, int, any?, int? -> tensor"),
    n("tensor", "tomar", "any, any, int? -> tensor"),
    n("tensor", "juntar", "any, any, int? -> tensor"),
    n("tensor", "sumar_en", "any, any, any, int? -> tensor"),
    n("tensor", "expandir", "any, any -> tensor"),
    n("tensor", "sumar_a", "any, any -> tensor"),
    n("tensor", "triangular", "any, int? -> tensor"),
    n("tensor", "rellenar", "any, list, num? -> tensor"),
    n("tensor", "producto", "any, any, bool?, bool? -> tensor"),
    n("tensor", "resolver", "any, any -> tensor"),
    n("tensor", "svd", "any -> map"),
    n("tensor", "convolucion", "any, any, int?, int? -> tensor"),
    n("tensor", "agrupar", "any, int, any?, text? -> tensor"),
    n("tensor", "ventanas", "any, int, int, int?, int? -> tensor"),
    n("tensor", "desde_ventanas", "any, any, int, int, int?, int? -> tensor"),
    n("tensor", "guardar", "text, map, map? -> void"),
    n("tensor", "cargar", "text -> map"),
    n("tensor", "memoria", "int? -> map"),
    n("tensor", "hilos", "int? -> int"),
    n("lienzo", "abrir", "int, int, text? -> void"),
    n("lienzo", "limpiar", "text? -> void"),
    n("lienzo", "rectangulo", "num, num, num, num, text, num? -> void"),
    n("lienzo", "circulo", "num, num, num, text, num? -> void"),
    n("lienzo", "linea", "num, num, num, num, text, num? -> void"),
    n("lienzo", "poligono", "list, text, num? -> void"),
    n("lienzo", "texto", "any, num, num, text, num?, text? -> void"),
    n("lienzo", "imagen", "text, num, num, num?, num? -> bool"),
    n("lienzo", "teclas", "bool? -> texts"),
    n("lienzo", "raton", "-> map"),
    n("lienzo", "animar", "any -> void"),
    n("lienzo", "detener", "-> void"),
];

/// Names of the native modules, without repetitions and in catalogue order.
pub fn module_names() -> Vec<&'static str> {
    let mut out: Vec<&str> = Vec::new();
    for native in NATIVES {
        if !native.module.is_empty() && !out.contains(&native.module) {
            out.push(native.module);
        }
    }
    out
}

/// The closest candidate to a misspelled name, if any is close enough to be a typo.
pub fn suggest<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = match name.chars().count() {
        0..=2 => return None,
        3..=5 => 1,
        6..=8 => 2,
        _ => 3,
    };
    candidates
        .into_iter()
        .map(|c| (distance(name, c), c))
        .filter(|(d, _)| *d <= limit)
        .min()
        .map(|(_, c)| c)
}

/// Edit distance where swapping two neighbouring letters counts as one mistake.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(row[j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_signature_is_well_formed() {
        for native in NATIVES {
            native.ty();
        }
    }

    #[test]
    fn suggestions_are_only_made_for_typos() {
        let names = ["sqrt", "round", "random"];
        assert_eq!(suggest("sqtr", names), Some("sqrt"));
        assert_eq!(suggest("rnadom", names), Some("random"));
        assert_eq!(suggest("nada", names), None);
        assert_eq!(suggest("x", ["y"]), None);
    }
}
