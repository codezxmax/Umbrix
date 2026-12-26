//! Native operations on lists, maps and texts.

use crate::text::Text;
use crate::value::{compare_int_float, Value};
use std::cmp::Ordering;

/// Key that sorts texts the way a dictionary does: ignoring case and accents, with the
/// ñ right after the n.
fn collation_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let base = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ç' => 'c',
            'ñ' => {
                out.push('n');
                '~'
            }
            other => other,
        };
        out.push(base);
    }
    out
}

pub fn compare(a: &Value, b: &Value) -> Result<Ordering, String> {
    Ok(match (a, b) {
        (Value::Int(a), Value::Int(b)) => a.cmp(b),
        (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
        (Value::Int(a), Value::Float(b)) => {
            compare_int_float(*a, *b).unwrap_or_else(|| (*a as f64).total_cmp(b))
        }
        (Value::Float(_), Value::Int(_)) => compare(b, a)?.reverse(),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Text(a), Value::Text(b)) => collation_key(a)
            .cmp(&collation_key(b))
            .then_with(|| a.cmp(b)),
        _ => {
            return Err(format!(
                "No se pueden ordenar juntos '{}' y '{}'",
                a.type_name(),
                b.type_name()
            ))
        }
    })
}

/// Sorts by key, keeping the original order of equal ones.
pub fn sort_by_keys(mut items: Vec<(Value, Value)>) -> Result<Vec<Value>, String> {
    let mut problem = None;
    items.sort_by(|(a, _), (b, _)| {
        compare(a, b).unwrap_or_else(|e| {
            problem.get_or_insert(e);
            Ordering::Equal
        })
    });
    match problem {
        Some(e) => Err(e),
        None => Ok(items.into_iter().map(|(_, v)| v).collect()),
    }
}

fn list(items: Vec<Value>) -> Value {
    Value::list(items)
}

pub fn keys_and_values(v: &Value) -> Result<Vec<(Text, Value)>, String> {
    let own = |(k, v): (&Text, &Value)| (k.clone(), v.clone());
    match v {
        Value::Map(m) => Ok(m.borrow().iter().map(own).collect()),
        Value::Shape(s) => Ok(s.view().iter().map(own).collect()),
        other => Err(format!("Se esperaba un mapa, no '{}'", other.type_name())),
    }
}

/// Turns a position that may count from the end into a valid boundary.
pub(crate) fn boundary(at: i64, len: usize) -> usize {
    let at = if at < 0 {
        at.saturating_add(len as i64).max(0)
    } else {
        at
    };
    (at as usize).min(len)
}

/// `slice(x, start, end)`: `end` is not included; negative positions count from the end.
pub fn slice(v: &Value, start: i64, end: Option<i64>) -> Result<Value, String> {
    if let Value::Tensor(t) = v {
        return crate::tensor::rows(t, start, end);
    }
    let range = |len: usize| {
        let from = boundary(start, len);
        from..boundary(end.unwrap_or(len as i64), len).max(from)
    };
    match v {
        Value::List(l) => {
            let l = l.borrow();
            Ok(list(l[range(l.len())].to_vec()))
        }
        Value::Text(s) => {
            let range = range(s.char_count());
            Ok(Value::Text(s.slice(range.start, range.end)))
        }
        Value::Bytes(b) => {
            let b = b.borrow();
            Ok(crate::bytes::new(b[range(b.len())].to_vec()))
        }
        other => Err(format!(
            "cortar() necesita un texto o una lista, no '{}'",
            other.type_name()
        )),
    }
}

/// Position of the first match, or -1.
pub fn index_of(v: &Value, target: &Value) -> Result<i64, String> {
    let found = match (v, target) {
        (Value::List(l), _) => l.borrow().iter().position(|x| x.equals(target)),
        (Value::Bytes(b), Value::Int(n)) => b.borrow().iter().position(|x| i64::from(*x) == *n),
        (Value::Bytes(b), Value::Bytes(what)) => {
            let (b, what) = (b.borrow(), what.borrow());
            (0..(b.len() + 1).saturating_sub(what.len())).find(|at| b[*at..].starts_with(&what))
        }
        (Value::Text(s), Value::Text(t)) => s.find(t.as_str()).map(|at| s[..at].chars().count()),
        _ => {
            return Err(format!(
                "posicion() busca en una lista o un texto dentro de otro, no '{}' en '{}'",
                target.type_name(),
                v.type_name()
            ))
        }
    };
    Ok(found.map_or(-1, |i| i as i64))
}

/// Takes an entry out of a map (by key) or a list (by position) and returns it.
pub fn remove(v: &Value, key: &Value) -> Result<Value, String> {
    match (v, key) {
        (Value::Map(m), Value::Text(k)) => m
            .borrow_mut()
            .remove(k)
            .ok_or_else(|| format!("Clave '{}' no encontrada en el mapa", k)),
        (Value::List(l), Value::Int(i)) => {
            let mut l = l.borrow_mut();
            match usize::try_from(*i) {
                Ok(i) if i < l.len() => Ok(l.remove(i)),
                _ => Err(format!("Índice {} fuera de rango (longitud {})", i, l.len())),
            }
        }
        (Value::Bytes(b), Value::Int(i)) => {
            let mut b = b.borrow_mut();
            match usize::try_from(*i) {
                Ok(i) if i < b.len() => Ok(Value::Int(i64::from(b.remove(i)))),
                _ => Err(format!("Índice {} fuera de rango (longitud {})", i, b.len())),
            }
        }
        _ => Err(format!(
            "quitar() espera (mapa, clave) o (lista, índice), no ('{}', '{}')",
            v.type_name(),
            key.type_name()
        )),
    }
}

/// Reads CSV text. Quoted cells may contain separators, line breaks and doubled quotes;
/// spaces around the unquoted ones are ignored, and so are empty lines.
pub fn parse_csv(text: &str, separator: char) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let finish = |cell: &mut String, quoted: &mut bool| {
        let raw = std::mem::take(cell);
        if std::mem::take(quoted) {
            raw
        } else {
            raw.trim().to_string()
        }
    };
    while let Some(c) = chars.next() {
        if c == '"' && !quoted && cell.trim().is_empty() {
            quoted = true;
            cell.clear();
            while let Some(c) = chars.next() {
                if c != '"' {
                    cell.push(c);
                } else if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    break;
                }
            }
        } else if c == separator {
            row.push(finish(&mut cell, &mut quoted));
        } else if c == '\n' {
            let blank = row.is_empty() && !quoted && cell.trim().is_empty();
            let last = finish(&mut cell, &mut quoted);
            if !blank {
                row.push(last);
                rows.push(std::mem::take(&mut row));
            }
        } else if !quoted {
            cell.push(c);
        } else if !c.is_whitespace() {
            // Text after the closing quote: keep it rather than losing data.
            cell.push(c);
        }
    }
    if !row.is_empty() || quoted || !cell.trim().is_empty() {
        row.push(finish(&mut cell, &mut quoted));
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_sort_like_in_a_dictionary() {
        let mut names = ["Zoe", "ñu", "álvaro", "Nube", "Ana", "nz", "oso"];
        names.sort_by_key(|n| collation_key(n));
        assert_eq!(names, ["álvaro", "Ana", "Nube", "nz", "ñu", "oso", "Zoe"]);
    }

    #[test]
    fn slices_clamp_and_count_from_the_end() {
        let text = Value::Text("ñandú".into());
        let cut = |a, b| slice(&text, a, b).unwrap().to_string();
        assert_eq!(cut(0, Some(2)), "ña");
        assert_eq!(cut(-2, None), "dú");
        assert_eq!(cut(1, Some(-1)), "and");
        assert_eq!(cut(3, Some(1)), "");
        assert_eq!(cut(0, Some(i64::MAX)), "ñandú");
        assert_eq!(cut(i64::MIN, None), "ñandú");
    }

    #[test]
    fn csv_follows_the_usual_quoting_rules() {
        let rows = parse_csv(
            "\u{feff}a, b ,c\r\n\"x,y\",\"di \"\"hola\"\"\",\"dos\nlíneas\"\n\n1,,\n\"\"",
            ',',
        );
        assert_eq!(
            rows,
            vec![
                vec!["a", "b", "c"],
                vec!["x,y", "di \"hola\"", "dos\nlíneas"],
                vec!["1", "", ""],
                vec![""],
            ]
        );
        assert_eq!(parse_csv("a;b,c", ';'), vec![vec!["a", "b,c"]]);
        assert!(parse_csv("", ',').is_empty());
    }
}
