//! Says pieces of a program in Spanish: values as things ("el largo de `xs`") and
//! statements as steps ("Agrega 3 a `xs`").

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use umbrix_ast::natives::NATIVES;
use umbrix_ast::{
    AssignTarget, BinaryOp, Expr, ExprKind, MatchPattern, Span, Stmt, StmtKind, Type, UnaryOp,
};
use umbrix_eval::modules::{plain_name, Sources};

/// Longer than this, a phrase is harder to read than the code.
const MAX_PHRASE: usize = 150;
const MAX_TEXT: usize = 60;
const MAX_CODE: usize = 70;
const MAX_DEPTH: usize = 6;

/// One step, with the ones inside it.
pub struct Step {
    pub text: String,
    pub inner: Vec<Step>,
    /// The comment that the author wrote above it.
    pub note: String,
}

impl Step {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            inner: Vec::new(),
            note: String::new(),
        }
    }

    fn with(text: impl Into<String>, inner: Vec<Step>) -> Self {
        Self {
            text: text.into(),
            inner,
            note: String::new(),
        }
    }
}

struct Saying {
    value: &'static str,
    order: &'static str,
}

/// The sayings of `frases.txt`, by name and by name with the number of arguments.
fn sayings() -> &'static HashMap<&'static str, Saying> {
    static SAYINGS: OnceLock<HashMap<&str, Saying>> = OnceLock::new();
    SAYINGS.get_or_init(|| {
        include_str!("frases.txt")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .map(|l| {
                let parts: Vec<&str> = l.split('|').map(str::trim).collect();
                (parts[0], Saying { value: parts[1], order: parts[2] })
            })
            .collect()
    })
}

/// The first name of a native function: `ordenar` is `sort`.
pub fn native_name(module: &str, name: &str) -> Option<String> {
    let native = NATIVES
        .iter()
        .find(|n| n.module == module && (n.name == name || n.aliases.contains(&name)))?;
    Some(match module {
        "" => native.name.to_string(),
        _ => format!("{}.{}", module, native.name),
    })
}

/// What is called: a native by its first name, an action or something else.
pub enum Callee<'a> {
    Native(String),
    /// An action of the program or of a module, by its last name.
    Action(&'a str),
    /// `objeto.accion`
    Method(&'a Expr, &'a str),
    Other,
}

pub fn callee_of(callee: &Expr) -> Callee<'_> {
    match &callee.kind {
        ExprKind::Ident(name) => match native_name("", name) {
            Some(native) => Callee::Native(native),
            None => Callee::Action(name),
        },
        ExprKind::FieldAccess { object, field } | ExprKind::OptionalField { object, field } => {
            if let ExprKind::Ident(module) = &object.kind {
                if let Some(native) = native_name(module, field) {
                    return Callee::Native(native);
                }
            }
            Callee::Method(object, field)
        }
        ExprKind::Grouping(inner) => callee_of(inner),
        _ => Callee::Other,
    }
}

/// `un número entero`, for a type of the program.
pub fn type_phrase(ty: &Type) -> String {
    match ty {
        Type::Int => "un número entero".into(),
        Type::Float | Type::Number => "un número".into(),
        Type::Bool => "verdadero o falso".into(),
        Type::Text => "un texto".into(),
        Type::List(inner) => match plural(inner) {
            Some(things) => format!("una lista de {}", things),
            None => "una lista".into(),
        },
        Type::Map(inner) => match plural(inner) {
            Some(things) => format!("un mapa de {}", things),
            None => "un mapa".into(),
        },
        Type::Optional(inner) => format!("{}, o nada", type_phrase(inner)),
        Type::Act { .. } => "una acción".into(),
        Type::Void => "nada".into(),
        Type::Any => "cualquier valor".into(),
        other => format!("`{}`", plain_name(&other.to_string())),
    }
}

fn plural(ty: &Type) -> Option<String> {
    Some(match ty {
        Type::Int => "números enteros".into(),
        Type::Float | Type::Number => "números".into(),
        Type::Text => "textos".into(),
        Type::Bool => "valores verdadero o falso".into(),
        Type::List(_) => "listas".into(),
        Type::Map(_) => "mapas".into(),
        Type::Any => return None,
        other => format!("`{}`", plain_name(&other.to_string())),
    })
}

/// `a, b y c`
pub fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => {
            let word = if last.trim_start_matches(['`', '«']).starts_with(['i', 'I']) { "e" } else { "y" };
            format!("{} {} {}", first.join(", "), word, last)
        }
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

fn cut(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= most {
        return flat;
    }
    let start: String = flat.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

pub struct Narrator<'a> {
    pub sources: &'a Sources,
    /// The actions of the library that the program can use.
    pub library: HashSet<&'a str>,
}

impl Narrator<'_> {
    /// The code as it was written.
    fn written(&self, span: Span) -> String {
        let text = self.sources.get(span.file).map_or("", |(_, text)| text);
        cut(text.get(span.start..span.end).unwrap_or_default(), MAX_CODE)
    }

    fn code(&self, e: &Expr) -> String {
        format!("`{}`", self.written(e.span).replace('`', "'"))
    }

    fn name(&self, name: &str) -> String {
        format!("`{}`", plain_name(name))
    }

    /// A value as a thing.
    pub fn value(&self, e: &Expr) -> String {
        self.value_at(e, 0)
    }

    fn value_at(&self, e: &Expr, depth: usize) -> String {
        if depth > MAX_DEPTH {
            return self.code(e);
        }
        let phrase = self.try_value(e, depth);
        if phrase.chars().count() <= MAX_PHRASE {
            return phrase;
        }
        // Better without the details than with half of them.
        match &e.kind {
            ExprKind::Call { callee, .. } => match callee_of(callee) {
                Callee::Action(name) => format!("el resultado de {}", self.name(name)),
                Callee::Method(_, name) => format!("el resultado de `{}`", name),
                _ => self.code(e),
            },
            _ => self.code(e),
        }
    }

    /// `persona.nombre` or `self.total`: names and nothing else.
    fn is_path(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Ident(_) => true,
            ExprKind::FieldAccess { object, .. } | ExprKind::OptionalField { object, .. } => Self::is_path(object),
            _ => false,
        }
    }

    /// A value with something before it: `el valor 5` instead of a loose 5.
    fn stored(&self, e: &Expr) -> String {
        let phrase = self.value(e);
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) => format!("el número {}", phrase),
            ExprKind::Text(_) if !phrase.starts_with('«') => phrase,
            ExprKind::Text(_) | ExprKind::Template(_) => format!("el texto {}", phrase),
            ExprKind::Unary { op: UnaryOp::Neg, .. } | ExprKind::Binary { .. } if phrase.starts_with('`') => {
                format!("el resultado de {}", phrase)
            }
            _ if phrase.starts_with('`') && Self::is_path(e) => format!("el valor de {}", phrase),
            _ => phrase,
        }
    }

    fn try_value(&self, e: &Expr, depth: usize) -> String {
        let inner = |e: &Expr| self.value_at(e, depth + 1);
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) => self.written(e.span),
            ExprKind::Bool(true) => "verdadero".into(),
            ExprKind::Bool(false) => "falso".into(),
            ExprKind::Null => "nada".into(),
            ExprKind::Text(t) if t.is_empty() => "un texto vacío".into(),
            ExprKind::Text(t) if t == " " => "un espacio".into(),
            ExprKind::Text(t) if t.trim().is_empty() => self.code(e),
            ExprKind::Text(t) => format!("«{}»", cut(t, MAX_TEXT)),
            ExprKind::Template(_) => {
                let code = self.written(e.span);
                format!("«{}»", cut(code.trim_matches('"'), MAX_TEXT))
            }
            ExprKind::Ident(name) if name == "self" => "ella misma".into(),
            ExprKind::Ident(name) => self.name(name),
            ExprKind::Placeholder => "el valor".into(),
            ExprKind::List(items) if items.is_empty() => "una lista vacía".into(),
            ExprKind::List(items) => match items.as_slice() {
                [Expr { kind: ExprKind::Spread(all), .. }, rest @ ..] if !rest.is_empty() => {
                    let added: Vec<String> = rest.iter().map(inner).collect();
                    format!("{} con {} al final", inner(all), listed(&added))
                }
                [Expr { kind: ExprKind::Spread(all), .. }] => format!("una copia de {}", inner(all)),
                _ => format!("la lista {}", self.code(e)),
            },
            ExprKind::Map(entries) if entries.is_empty() => "un mapa vacío".into(),
            ExprKind::Map(entries) => {
                let mut keys: Vec<String> = entries
                    .iter()
                    .filter(|(k, _)| !k.trim().is_empty())
                    .map(|(k, _)| format!("`{}`", cut(k, 30).replace('`', "'")))
                    .collect();
                if let ([], Some((_, all))) = (keys.as_slice(), entries.first()) {
                    return match &all.kind {
                        ExprKind::Spread(all) => format!("una copia de {}", inner(all)),
                        _ => self.code(e),
                    };
                }
                if keys.len() > 8 {
                    let more = keys.len() - 7;
                    keys.truncate(7);
                    keys.push(format!("{} claves más", more));
                }
                format!("un mapa con {}", listed(&keys))
            }
            ExprKind::ShapeInit { name, fields } if fields.is_empty() => {
                format!("un {} nuevo", self.name(name))
            }
            ExprKind::ShapeInit { name, fields } => {
                let given: Vec<String> =
                    fields.iter().map(|(f, v)| format!("{}: {}", f, inner(v))).collect();
                format!("un {} nuevo ({})", self.name(name), given.join(", "))
            }
            ExprKind::FieldAccess { object, field } => match &object.kind {
                ExprKind::Ident(module) if native_name(module, field).is_some() => self.code(e),
                // `Color.Rojo`
                ExprKind::Ident(n) if n.starts_with(char::is_uppercase) => self.code(e),
                _ if Self::is_path(object) => {
                    let code = self.written(e.span);
                    match code.strip_prefix("self.") {
                        Some(own) => format!("su `{}`", own),
                        None => format!("`{}`", code),
                    }
                }
                _ => format!("`{}` de {}", field, inner(object)),
            },
            ExprKind::OptionalField { object, field } => {
                format!("`{}` de {} (o nada, si falta)", field, inner(object))
            }
            ExprKind::Index { object, index } => match &index.kind {
                ExprKind::Int(0) => format!("el primer elemento de {}", inner(object)),
                ExprKind::Int(1) => format!("el segundo elemento de {}", inner(object)),
                ExprKind::Text(key) => format!("`{}` de {}", key, inner(object)),
                _ if self.is_last(object, index) => format!("el último elemento de {}", inner(object)),
                _ => format!("lo que {} tiene en {}", inner(object), inner(index)),
            },
            ExprKind::Rescue { expr, fallback } => {
                if let ExprKind::Call { callee, args } = &fallback.kind {
                    if let (Callee::Native(n), [message]) = (callee_of(callee), args.as_slice()) {
                        if n == "fail" {
                            return format!("{} (si no se puede, falla con {})", inner(expr), inner(message));
                        }
                    }
                }
                format!("{} (o {}, si falla o falta)", inner(expr), inner(fallback))
            }
            ExprKind::Bridge { lang, code } => format!("lo que muestra el código {} {}", lang, inner(code)),
            ExprKind::Unary { op: UnaryOp::Neg, operand }
                if matches!(operand.kind, ExprKind::Int(_) | ExprKind::Float(_)) =>
            {
                self.written(e.span)
            }
            ExprKind::Unary { op: UnaryOp::Neg, .. } => self.code(e),
            ExprKind::Unary { op: UnaryOp::Not, .. } => format!("si {}", self.condition(e, depth + 1)),
            ExprKind::Binary { left, op: BinaryOp::Range, right } => {
                let (from, to) = (inner(left), self.range_end(e, right, depth));
                format!("los números desde {} hasta {}", from, to)
            }
            ExprKind::Binary { op, .. } if is_question(*op) => {
                format!("si {}", self.condition(e, depth + 1))
            }
            ExprKind::Binary { .. } => self.code(e),
            ExprKind::Call { callee, args } => self.call(e, callee, args, depth),
            ExprKind::Grouping(g) => inner(g),
            ExprKind::If { condition, then_value, else_value } => format!(
                "{} si {}, y si no {}",
                inner(then_value),
                self.condition(condition, depth + 1),
                inner(else_value)
            ),
            ExprKind::Match { subject, .. } => format!("un valor que depende de {}", inner(subject)),
            ExprKind::Lambda { params, body } => match body.as_slice() {
                [Stmt { kind: StmtKind::Give(Some(result)), .. }] => match params.as_slice() {
                    [] => format!("la acción que da {}", inner(result)),
                    _ => format!("la acción que con {} da {}", self.names(params), inner(result)),
                },
                _ => "una acción de varios pasos".into(),
            },
            ExprKind::Spawn { .. } => "una tarea que corre al mismo tiempo que el resto".into(),
            ExprKind::Spread(all) => format!("todo lo de {}", inner(all)),
            ExprKind::Named { name, value } => format!("{} = {}", name, inner(value)),
        }
    }

    /// `xs[len(xs) - 1]`
    fn is_last(&self, list: &Expr, index: &Expr) -> bool {
        let written = self.written(index.span).replace(' ', "");
        written == format!("len({})-1", self.written(list.span).replace(' ', ""))
    }

    /// `antes de 10` or `10 incluido`, for the end of a range.
    fn range_end(&self, range: &Expr, end: &Expr, depth: usize) -> String {
        let text = self.sources.get(range.span.file).map_or("", |(_, text)| text);
        let written = text.get(range.span.start..range.span.end).unwrap_or_default();
        if let (true, ExprKind::Binary { left, .. }) = (written.contains("..="), &end.kind) {
            return format!("{} inclusive", self.value_at(left, depth + 1));
        }
        format!("antes de {}", self.value_at(end, depth + 1))
    }

    fn names(&self, names: &[String]) -> String {
        listed(&names.iter().map(|n| self.name(n)).collect::<Vec<_>>())
    }

    /// `html"<p>{nombre}</p>"`: a tag before a text.
    fn tagged(&self, tag: &str, e: &Expr) -> String {
        let written = self.written(e.span);
        let text = written.trim_start_matches(|c| c != '"').trim_matches('"').trim();
        match plain_name(tag).as_str() {
            "html" => format!("el HTML «{}»", text),
            "sql" => format!("la consulta «{}»", text),
            "comando" => format!("la orden «{}»", text),
            name => format!("el resultado de `{}` con el texto «{}»", name, text),
        }
    }

    fn call(&self, e: &Expr, callee: &Expr, args: &[Expr], depth: usize) -> String {
        let inner = |e: &Expr| self.value_at(e, depth + 1);
        if let (Some(_), ExprKind::Ident(tag)) = (e.as_tagged_text(), &callee.kind) {
            return self.tagged(tag, e);
        }
        match callee_of(callee) {
            Callee::Native(name) => {
                if let Some(phrase) = self.of_each(&name, args, depth) {
                    return phrase;
                }
                if name == "contains" {
                    return format!("si {}", self.condition(e, depth + 1));
                }
                if name == "format" {
                    return args.first().map_or(self.code(e), inner);
                }
                if name == "attempt" {
                    // `intentar(\() => ...)`: what is tried, not the action that wraps it.
                    if let [Expr { kind: ExprKind::Lambda { params, body }, .. }] = args {
                        if let ([], [Stmt { kind: StmtKind::Give(Some(tried)), .. }]) = (params.as_slice(), body.as_slice()) {
                            if let ExprKind::Call { callee, .. } = &tried.kind {
                                if let Callee::Action(name) = callee_of(callee) {
                                    return format!("cómo resultó intentar {}", self.name(name));
                                }
                            }
                            return format!("cómo resultó intentar esto: {}", inner(tried));
                        }
                    }
                }
                let given: Vec<String> = args.iter().map(inner).collect();
                if let ("slice", [_, from, rest @ ..]) = (name.as_str(), args) {
                    if let Some(phrase) = part(&given[0], from, rest.first()) {
                        return phrase;
                    }
                }
                if let ("remove", [_, Expr { kind: ExprKind::Int(0), .. }]) = (name.as_str(), args) {
                    return format!("el primer elemento de {}, que se quita", given[0]);
                }
                match say(&name, &given, false) {
                    Some(phrase) => phrase,
                    None => self.code(e),
                }
            }
            Callee::Action(name) if name.starts_with(char::is_uppercase) => self.code(e),
            Callee::Action(name) => {
                let given: Vec<String> = args.iter().map(inner).collect();
                if self.library.contains(name) {
                    if let Some(phrase) = say(&plain_name(name), &given, false) {
                        return phrase;
                    }
                }
                let written = self.written(e.span);
                match args {
                    [] => format!("el resultado de {}", self.name(name)),
                    // Inside another one, so it is clear which data are of which.
                    _ if depth > 0 && written.chars().count() < 45 && written.starts_with(&plain_name(name)) => {
                        self.code(e)
                    }
                    _ => format!("el resultado de {} con {}", self.name(name), self.arguments(args, depth)),
                }
            }
            Callee::Method(object, name) => {
                // `Figura.Circulo(2.0)`
                if matches!(&object.kind, ExprKind::Ident(n) if n.starts_with(char::is_uppercase)) {
                    return self.code(e);
                }
                let owner = match &object.kind {
                    ExprKind::Ident(n) if n == "self" => String::new(),
                    // A chain of actions reads better as it was written.
                    ExprKind::Call { .. } => return self.code(e),
                    _ => format!(" de {}", inner(object)),
                };
                match args {
                    [] => format!("el resultado de `{}`{}", name, owner),
                    _ => format!("el resultado de `{}`{} con {}", name, owner, self.arguments(args, depth)),
                }
            }
            Callee::Other => self.code(e),
        }
    }

    fn arguments(&self, args: &[Expr], depth: usize) -> String {
        let given: Vec<String> = args.iter().map(|a| self.value_at(a, depth + 1)).collect();
        // With commas nobody would know which data are of which action.
        let is_long = |g: &String| g.contains(" con ") || g.contains(" y ");
        if given.len() > 1 && given.iter().any(is_long) {
            return format!("estos datos: {}", given.join("; "));
        }
        listed(&given)
    }

    /// `map`, `filter` and the like, which speak about each element.
    fn of_each(&self, name: &str, args: &[Expr], depth: usize) -> Option<String> {
        let inner = |e: &Expr| self.value_at(e, depth + 1);
        let [list, rest @ ..] = args else {
            return None;
        };
        let action = rest.last()?;
        let single = match &action.kind {
            ExprKind::Lambda { params, body } => match body.as_slice() {
                [Stmt { kind: StmtKind::Give(Some(result)), .. }] => Some((params, result)),
                _ => None,
            },
            _ => None,
        };
        let is_many = matches!(&action.kind, ExprKind::Lambda { .. }) && single.is_none();
        Some(match (name, single) {
            ("map", Some((params, result))) => {
                format!("{} para cada {} de {}", inner(result), self.names(params), inner(list))
            }
            ("map", None) if is_many => format!("el resultado de un cálculo para cada elemento de {}", inner(list)),
            ("map", None) => format!("el resultado de {} para cada elemento de {}", inner(action), inner(list)),
            ("filter", Some((params, result))) => format!(
                "los {} de {} donde {}",
                self.names(params),
                inner(list),
                self.condition(result, depth + 1)
            ),
            ("filter", None) if is_many => format!("los elementos de {} que cumplen una condición", inner(list)),
            ("filter", None) => format!("los elementos de {} que cumplen {}", inner(list), inner(action)),
            ("sort_by", Some((_, result))) => format!("{} en orden según {}", inner(list), inner(result)),
            ("sort_by", None) => format!("{} en el orden que dice {}", inner(list), inner(action)),
            ("reduce", _) => format!("todo {} combinado en un solo valor, desde {}", inner(list), inner(&rest[0])),
            _ => return None,
        })
    }

    /// A condition as a sentence: `n` es mayor que 5.
    pub fn condition(&self, e: &Expr, depth: usize) -> String {
        if depth > MAX_DEPTH {
            return format!("se cumple {}", self.code(e));
        }
        let phrase = self.try_condition(e, depth, false);
        if phrase.chars().count() > MAX_PHRASE {
            return format!("se cumple {}", self.code(e));
        }
        phrase
    }

    fn try_condition(&self, e: &Expr, depth: usize, not: bool) -> String {
        let inner = |e: &Expr| self.value_at(e, depth + 1);
        let no = if not { "no " } else { "" };
        match &e.kind {
            ExprKind::Grouping(g) => self.try_condition(g, depth, not),
            ExprKind::Unary { op: UnaryOp::Not, operand } => self.try_condition(operand, depth + 1, !not),
            ExprKind::Binary { left, op: op @ (BinaryOp::And | BinaryOp::Or), right } => {
                // No (a y b) is no a o no b.
                let word = if (*op == BinaryOp::And) != not { "y" } else { "o" };
                format!(
                    "{} {} {}",
                    self.try_condition(left, depth + 1, not),
                    word,
                    self.try_condition(right, depth + 1, not)
                )
            }
            ExprKind::Binary { left, op, right } if is_question(*op) => {
                let op = if not { opposite(*op) } else { *op };
                let is_nothing = |e: &Expr| matches!(e.kind, ExprKind::Null);
                let is_empty = |e: &Expr| {
                    matches!(&e.kind, ExprKind::Text(t) if t.is_empty())
                        || matches!(&e.kind, ExprKind::List(l) if l.is_empty())
                };
                // `len(xs) == 0`
                let measured = match (&left.kind, &right.kind) {
                    (ExprKind::Call { callee, args }, ExprKind::Int(0)) => match callee_of(callee) {
                        Callee::Native(n) if n == "len" => args.first(),
                        _ => None,
                    },
                    _ => None,
                };
                match (op, measured) {
                    (BinaryOp::Eq, Some(list)) => return format!("{} no tiene nada", inner(list)),
                    (BinaryOp::Gt | BinaryOp::Neq, Some(list)) => {
                        return format!("{} tiene algo", inner(list))
                    }
                    _ => {}
                }
                match op {
                    BinaryOp::Eq if is_nothing(right) => format!("no hay {}", inner(left)),
                    BinaryOp::Neq if is_nothing(right) => format!("hay {}", inner(left)),
                    BinaryOp::Eq if is_empty(right) => format!("{} no tiene nada", inner(left)),
                    BinaryOp::Neq if is_empty(right) => format!("{} tiene algo", inner(left)),
                    _ => {
                        let word = match op {
                            BinaryOp::Eq => "es igual a",
                            BinaryOp::Neq => "es distinto de",
                            BinaryOp::Lt => "es menor que",
                            BinaryOp::Lte => "es menor o igual que",
                            BinaryOp::Gt => "es mayor que",
                            _ => "es mayor o igual que",
                        };
                        format!("{} {} {}", inner(left), word, inner(right))
                    }
                }
            }
            ExprKind::Call { callee, args } => match (callee_of(callee), args.as_slice()) {
                (Callee::Native(n), [place, what]) if n == "contains" => {
                    format!("{} {}está en {}", inner(what), no, inner(place))
                }
                (Callee::Native(n), [text, start]) if n == "starts_with" => {
                    format!("{} {}empieza con {}", inner(text), no, inner(start))
                }
                (Callee::Native(n), [text, end]) if n == "ends_with" => {
                    format!("{} {}termina con {}", inner(text), no, inner(end))
                }
                (Callee::Native(n), [path]) if n == "fs.exists" => {
                    format!("{}existe {}", no, inner(path))
                }
                (Callee::Native(n), [pattern, text]) if n == "regex.is_match" => {
                    format!("{} {}tiene el patrón {}", inner(text), no, inner(pattern))
                }
                _ => format!("{}se cumple {}", no, self.code(e)),
            },
            ExprKind::Bool(b) => String::from(if *b != not { "siempre" } else { "nunca" }),
            ExprKind::Ident(_) | ExprKind::FieldAccess { .. } => {
                format!("{} es {}", inner(e), if not { "falso" } else { "verdadero" })
            }
            _ => format!("{}se cumple {}", no, self.code(e)),
        }
    }

    // ---------- Steps ----------

    pub fn steps(&self, stmts: &[Stmt]) -> Vec<Step> {
        self.steps_at(stmts, 0)
    }

    fn steps_at(&self, stmts: &[Stmt], depth: usize) -> Vec<Step> {
        let mut out = Vec::new();
        for s in stmts {
            let mut steps = self.step(s, depth);
            if let Some(first) = steps.first_mut() {
                let text = self.sources.get(s.span.file).map_or("", |(_, text)| text);
                let before = text.get(..s.span.start).and_then(|t| t.rsplit('\n').next());
                // Not the one of the action, when both are in the same line.
                if before.is_some_and(|b| b.trim().is_empty()) {
                    first.note = crate::doc::comment_above(text, s.span.line);
                }
            }
            out.extend(steps);
        }
        out
    }

    /// A title and what it contains, in one line when that is a single short step.
    fn under(&self, title: String, stmts: &[Stmt], depth: usize) -> Step {
        let mut inner = self.steps_at(stmts, depth + 1);
        if let [only] = inner.as_slice() {
            let line = format!("{}, {}", title, lower(&only.text));
            if only.inner.is_empty() && only.note.is_empty() && line.chars().count() < 110 {
                return Step::new(line);
            }
        }
        if inner.is_empty() {
            inner.push(Step::new("No hace nada"));
        }
        Step::with(format!("{}:", title), inner)
    }

    fn step(&self, s: &Stmt, depth: usize) -> Vec<Step> {
        if depth > MAX_DEPTH {
            return vec![Step::new(format!("Sigue con más pasos: `{}`", self.written(s.span)))];
        }
        let one = |text: String| vec![Step::new(text)];
        match &s.kind {
            StmtKind::Binding { name, mutable, value, .. } => match &value.kind {
                ExprKind::Match { subject, arms } => {
                    let cases = arms.iter().map(|a| {
                        let case = self.case(&a.pattern, a.guard.as_ref());
                        Step::new(format!("{}: {}", case, self.value(&a.value)))
                    });
                    let title = format!("Guarda en {}, según {}:", self.name(name), self.value(subject));
                    vec![Step::with(title, cases.collect())]
                }
                ExprKind::Spawn { body } => vec![Step::with(
                    format!("Inicia la tarea {}, que al mismo tiempo que lo demás:", self.name(name)),
                    self.steps_at(body, depth + 1),
                )],
                ExprKind::Lambda { params, body } => {
                    let with = match params.as_slice() {
                        [] => String::new(),
                        some => format!(", que recibe {}", self.names(some)),
                    };
                    let title = format!("Define la acción {}{}", self.name(name), with);
                    vec![self.under(title, body, depth)]
                }
                _ if *mutable => one(format!("Empieza {} con {}", self.name(name), self.stored(value))),
                _ => one(format!("Guarda en {} {}", self.name(name), self.stored(value))),
            },
            StmtKind::DestructureMap { names, rest, value, .. }
            | StmtKind::DestructureList { names, rest, value, .. } => {
                let mut parts = Vec::new();
                parts.extend(names.iter().map(|n| self.name(n)));
                parts.extend(rest.iter().map(|r| format!("el resto en {}", self.name(r))));
                one(format!("Reparte {} en {}", self.value(value), listed(&parts)))
            }
            StmtKind::Assign { target, value } => one(self.assign(target, value)),
            StmtKind::ActDecl { name, params, body, .. } => {
                let names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
                let with = match names.as_slice() {
                    [] => String::new(),
                    some => format!(", que recibe {}", self.names(some)),
                };
                let title = format!("Define la acción interna {}{}", self.name(name), with);
                vec![self.under(title, body, depth)]
            }
            StmtKind::ShapeDecl { .. }
            | StmtKind::ContractDecl { .. }
            | StmtKind::EnumDecl { .. }
            | StmtKind::Use { .. } => Vec::new(),
            StmtKind::Try { body, error, handler } => {
                let mut out = vec![Step::with("Intenta:", self.steps_at(body, depth + 1))];
                let known = error
                    .as_ref()
                    .map(|e| format!(" (el motivo queda en {})", self.name(e)))
                    .unwrap_or_default();
                out.push(self.under(format!("Si algo falla{}", known), handler, depth));
                out
            }
            StmtKind::Spawn { body } => vec![Step::with(
                "Al mismo tiempo que lo demás:",
                self.steps_at(body, depth + 1),
            )],
            StmtKind::Give(None) => one("Termina aquí".into()),
            StmtKind::Give(Some(e)) => match &e.kind {
                ExprKind::Null => one("Termina aquí, sin dar nada".into()),
                ExprKind::Match { subject, arms } => {
                    let cases = arms.iter().map(|a| {
                        let case = self.case(&a.pattern, a.guard.as_ref());
                        Step::new(format!("{}: {}", case, self.value(&a.value)))
                    });
                    vec![Step::with(format!("Da un valor según {}:", self.value(subject)), cases.collect())]
                }
                // An action without a result gives what the last call gives: nothing.
                ExprKind::Call { callee, args } => match self.deed(callee, args) {
                    Some(order) => one(order),
                    None => one(self.gives(e)),
                },
                _ => one(self.gives(e)),
            },
            StmtKind::Say(e) => one(format!("Muestra {}", self.value(e))),
            StmtKind::When { condition, then_branch, else_branch } => {
                let title = format!("Si {}", self.condition(condition, 0));
                let mut out = vec![self.under(title, then_branch, depth)];
                let mut rest = else_branch.as_deref();
                while let Some(branch) = rest {
                    if let [Stmt { kind: StmtKind::When { condition, then_branch, else_branch }, .. }] = branch {
                        let title = format!("Si no, pero {}", self.condition(condition, 0));
                        out.push(self.under(title, then_branch, depth));
                        rest = else_branch.as_deref();
                    } else {
                        out.push(self.under("Si no".into(), branch, depth));
                        rest = None;
                    }
                }
                out
            }
            StmtKind::Match { subject, arms } => {
                let cases = arms
                    .iter()
                    .map(|a| self.under(self.case(&a.pattern, a.guard.as_ref()), &a.body, depth + 1));
                vec![Step::with(format!("Según {}:", self.value(subject)), cases.collect())]
            }
            StmtKind::LoopTimes { count, body } => {
                vec![self.under(format!("Repite {} veces", self.value(count)), body, depth)]
            }
            StmtKind::LoopWhile { condition, body } => {
                let title = match &condition.kind {
                    ExprKind::Bool(true) => "Repite sin fin, hasta que algo lo detenga".to_string(),
                    _ => format!("Mientras {}, repite", self.condition(condition, 0)),
                };
                vec![Step::with(format!("{}:", title), self.steps_at(body, depth + 1))]
            }
            StmtKind::LoopIn { var, value_var, iterable, body } => {
                let title = match (value_var, &iterable.kind) {
                    (None, ExprKind::Binary { left, op: BinaryOp::Range, right }) => format!(
                        "Con {} desde {} hasta {}",
                        self.name(var),
                        self.value(left),
                        self.range_end(iterable, right, 0)
                    ),
                    (Some(value), _) => format!(
                        "Para cada {} y su {} en {}",
                        self.name(var),
                        self.name(value),
                        self.value(iterable)
                    ),
                    (None, _) => format!("Para cada {} de {}", self.name(var), self.value(iterable)),
                };
                vec![self.under(title, body, depth)]
            }
            StmtKind::Stop => one("Termina el bucle".into()),
            StmtKind::Skip => one("Pasa a la vuelta siguiente".into()),
            StmtKind::ExprStmt(e) => self.expr_step(e, depth),
        }
    }

    fn gives(&self, e: &Expr) -> String {
        let phrase = self.stored(e);
        match phrase.strip_prefix("si ") {
            Some(question) => format!("Dice si {}", question),
            None => format!("Da {}", phrase),
        }
    }

    fn expr_step(&self, e: &Expr, depth: usize) -> Vec<Step> {
        if matches!(e.kind, ExprKind::Null) || matches!(&e.kind, ExprKind::Map(m) if m.is_empty()) {
            return vec![Step::new("No hace nada")];
        }
        let ExprKind::Call { callee, args } = &e.kind else {
            return vec![Step::new(format!("Calcula {}", self.value(e)))];
        };
        // An action with several steps inside, like the ones of a route, is told as steps.
        let long = args.iter().find_map(|a| {
            let a = match &a.kind {
                ExprKind::Named { value, .. } => value,
                _ => a,
            };
            match &a.kind {
                ExprKind::Lambda { params, body } if !matches!(body.as_slice(), [Stmt { kind: StmtKind::Give(_), .. }]) => {
                    Some((params, body))
                }
                _ => None,
            }
        });
        let text = self.order(callee, args).unwrap_or_else(|| match callee_of(callee) {
            Callee::Method(object, name) => {
                let owner = match &object.kind {
                    ExprKind::Ident(n) if n == "self" => String::new(),
                    ExprKind::Call { .. } => return format!("Ejecuta {}", self.code(e)),
                    _ => format!(" de {}", self.value(object)),
                };
                match args.as_slice() {
                    [] => format!("Llama a `{}`{}", name, owner),
                    _ => format!("Llama a `{}`{} con {}", name, owner, self.arguments(args, 0)),
                }
            }
            Callee::Action(name) => match args.as_slice() {
                [] => format!("Llama a {}", self.name(name)),
                _ => format!("Llama a {} con {}", self.name(name), self.arguments(args, 0)),
            },
            _ => format!("Ejecuta {}", self.code(e)),
        });
        // `web.serve(8080, { "GET /": ... })`
        if let (Callee::Native(name), [_, Expr { kind: ExprKind::Map(routes), .. }, ..]) = (callee_of(callee), args.as_slice()) {
            if name.ends_with(".serve") {
                let each = routes.iter().filter(|(k, _)| !k.is_empty()).map(|(route, answer)| {
                    let title = format!("Si piden «{}»", route);
                    match &answer.kind {
                        ExprKind::Lambda { body, .. } => self.under(title, body, depth + 1),
                        _ => Step::new(format!("{}, responde con {}", title, self.value(answer))),
                    }
                });
                return vec![Step::with(format!("{}:", text), each.collect())];
            }
        }
        let text = if text.chars().count() > MAX_PHRASE + 40 {
            format!("Ejecuta {}", self.code(e))
        } else {
            text
        };
        match long {
            Some((params, body)) => {
                let with = if params.is_empty() {
                    String::new()
                } else {
                    format!(" (recibe {})", self.names(params))
                };
                let inner = self.steps_at(body, depth + 2);
                vec![Step::with(text, vec![Step::with(format!("Esa acción{}:", with), inner)])]
            }
            None => vec![Step::new(text)],
        }
    }

    /// A known function used for what it does.
    fn order(&self, callee: &Expr, args: &[Expr]) -> Option<String> {
        let name = match callee_of(callee) {
            Callee::Native(name) => name,
            Callee::Action(name) if self.library.contains(name) => plain_name(name),
            _ => return None,
        };
        let given: Vec<String> = args.iter().map(|a| self.value(a)).collect();
        say(&name, &given, true)
    }

    /// The same, only when it is for what it does and not for what it gives.
    fn deed(&self, callee: &Expr, args: &[Expr]) -> Option<String> {
        self.order(callee, args).filter(|o| !o.starts_with("Calcula "))
    }

    fn assign(&self, target: &AssignTarget, value: &Expr) -> String {
        let place = match target {
            AssignTarget::Ident { name, .. } => self.name(name),
            AssignTarget::Field { object, field, .. } => match &object.kind {
                ExprKind::Ident(n) if n == "self" => format!("su `{}`", field),
                _ => format!("`{}` de {}", field, self.value(object)),
            },
            AssignTarget::Index { object, index, .. } => match &index.kind {
                ExprKind::Text(key) => format!("`{}` de {}", key, self.value(object)),
                _ => format!("el elemento {} de {}", self.value(index), self.value(object)),
            },
        };
        // `total += 5`, which the parser writes as `total = total + 5`.
        let place_span = match target {
            AssignTarget::Ident { span, .. }
            | AssignTarget::Index { span, .. }
            | AssignTarget::Field { span, .. } => *span,
        };
        if let ExprKind::Binary { left, op, right } = &value.kind {
            if self.written(left.span) == self.written(place_span) {
                let amount = self.value(right);
                match op {
                    BinaryOp::Add if is_text(right) => return format!("Agrega {} a {}", amount, place),
                    BinaryOp::Add => return format!("Suma {} a {}", amount, place),
                    BinaryOp::Sub => return format!("Resta {} a {}", amount, place),
                    BinaryOp::Mul => return format!("Multiplica {} por {}", place, amount),
                    BinaryOp::Div => return format!("Divide {} por {}", place, amount),
                    _ => {}
                }
            }
        }
        format!("Cambia {} a {}", place, self.value(value))
    }

    /// `Si es 1, 2 o 3`
    fn case(&self, pattern: &MatchPattern, guard: Option<&Expr>) -> String {
        let mut out = match pattern {
            MatchPattern::Wildcard if guard.is_some() => String::new(),
            MatchPattern::Wildcard => return "En cualquier otro caso".into(),
            other => format!("es {}", self.pattern(other)),
        };
        if let Some(guard) = guard {
            if !out.is_empty() {
                out.push_str(" y ");
            }
            out.push_str(&self.condition(guard, 0));
        }
        format!("Si {}", out)
    }

    fn pattern(&self, p: &MatchPattern) -> String {
        match p {
            MatchPattern::Wildcard => "cualquier cosa".into(),
            MatchPattern::Expr(e) => match &e.kind {
                ExprKind::Binary { left, op: BinaryOp::Range, right } => {
                    format!("un número desde {} hasta {}", self.value(left), self.range_end(e, right, 0))
                }
                ExprKind::Binary { left, op: BinaryOp::UpTo, right } => {
                    format!("un número desde {} hasta {}", self.value(left), self.value(right))
                }
                _ => self.value(e),
            },
            MatchPattern::Bind { name, .. } => self.name(name),
            MatchPattern::Variant { span, .. } => format!("`{}`", self.written(*span)),
            MatchPattern::List { items, rest: None, .. } if items.is_empty() => "una lista vacía".into(),
            MatchPattern::List { span, rest: None, .. } if p.bindings().is_empty() => {
                format!("la lista `{}`", self.written(*span))
            }
            MatchPattern::List { span, .. } => format!("una lista como `{}`", self.written(*span)),
            MatchPattern::Map { span, .. } => format!("un mapa como `{}`", self.written(*span)),
            MatchPattern::Any(options) => {
                let options: Vec<String> = options.iter().map(|o| self.pattern(o)).collect();
                options.join(" o ")
            }
        }
    }
}

fn is_text(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Text(_) | ExprKind::Template(_))
}

fn is_question(op: BinaryOp) -> bool {
    use BinaryOp::*;
    matches!(op, Eq | Neq | Lt | Lte | Gt | Gte | And | Or)
}

fn opposite(op: BinaryOp) -> BinaryOp {
    match op {
        BinaryOp::Eq => BinaryOp::Neq,
        BinaryOp::Neq => BinaryOp::Eq,
        BinaryOp::Lt => BinaryOp::Gte,
        BinaryOp::Lte => BinaryOp::Gt,
        BinaryOp::Gt => BinaryOp::Lte,
        BinaryOp::Gte => BinaryOp::Lt,
        other => other,
    }
}

fn lower(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| c.to_lowercase().chain(chars).collect())
}

/// `cortar(x, 0, -1)` and the like, which have a shorter way to be said.
fn part(whole: &str, from: &Expr, to: Option<&Expr>) -> Option<String> {
    let number = |e: &Expr| match &e.kind {
        ExprKind::Int(n) => Some(*n),
        ExprKind::Unary { op: UnaryOp::Neg, operand } => match operand.kind {
            ExprKind::Int(n) => Some(-n),
            _ => None,
        },
        _ => None,
    };
    Some(match (number(from)?, to.map(number)) {
        (-1, None) => format!("el último de {}", whole),
        (n, None) if n < 0 => format!("los últimos {} de {}", -n, whole),
        (1, None) => format!("{} sin el primero", whole),
        (n, None) => format!("{} sin los primeros {}", whole, n),
        (0, Some(Some(-1))) => format!("{} sin el último", whole),
        (0, Some(Some(n))) if n < 0 => format!("{} sin los últimos {}", whole, -n),
        (0, Some(Some(n))) => format!("los primeros {} de {}", n, whole),
        _ => return None,
    })
}

/// `de el` is `del`, except inside code and texts.
pub fn contracted(text: &str) -> String {
    let mut out = String::new();
    let mut quoted = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if quoted.is_none() {
            let joined = [(" de el ", " del "), (" a el ", " al ")];
            if let Some((from, to)) = joined.iter().find(|(from, _)| rest.starts_with(from)) {
                out.push_str(to.trim_end());
                rest = &rest[from.len() - 1..];
                continue;
            }
        }
        quoted = match (quoted, c) {
            (None, '`') => Some('`'),
            (None, '«') => Some('»'),
            (Some(end), c) if c == end => None,
            (now, _) => now,
        };
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// What `frases.txt` says of a native function, with its arguments in place.
fn say(name: &str, args: &[String], as_order: bool) -> Option<String> {
    let exact = format!("{}/{}", name, args.len());
    let saying = sayings().get(exact.as_str()).or_else(|| sayings().get(name))?;
    let (text, prefix) = match (as_order, saying.order, saying.value) {
        (true, "", "") | (false, _, "") => return None,
        (true, "", value) => (value, "Calcula "),
        (true, order, _) => (order, ""),
        (false, _, value) => (value, ""),
    };
    let mut out = String::from(prefix);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek().and_then(|d| d.to_digit(10)) {
            Some(n) if c == '$' => {
                chars.next();
                out.push_str(args.get(n as usize - 1)?);
            }
            _ => out.push(c),
        }
    }
    Some(if as_order { capital(&out) } else { out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_saying_is_about_a_function_that_exists() {
        for (name, saying) in sayings() {
            let name = name.split('/').next().unwrap();
            let (module, short) = name.split_once('.').unwrap_or(("", name));
            let modules = crate::catalog::modules();
            let is_library = modules.iter().any(|m| m.entries.iter().any(|e| e.name == name));
            assert!(native_name(module, short).as_deref() == Some(name) || is_library, "{name}");
            assert!(!saying.value.is_empty() || !saying.order.is_empty(), "{name}");
        }
    }

    #[test]
    fn lists_are_read_aloud() {
        let list = |items: &[&str]| listed(&items.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(list(&["a"]), "a");
        assert_eq!(list(&["a", "b", "c"]), "a, b y c");
        assert_eq!(list(&["`a`", "`isla`"]), "`a` e `isla`");
        assert_eq!(contracted("largo de el texto «de el» a el fin"), "largo del texto «de el» al fin");
    }
}
