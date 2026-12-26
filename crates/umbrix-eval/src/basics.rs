//! Natives on plain values: texts, lists, maps, numbers and bits.

use crate::builtins::Numbers;
use crate::collections;
use crate::text::Text;
use umbrix_ast::natives::NATIVES;
use umbrix_ast::Type;
use crate::value::Value;

/// First float that an `int` cannot hold.
const INT_LIMIT: f64 = 9_223_372_036_854_775_808.0;

/// The integer part of a number, if an `int` can hold it.
pub fn float_to_int(v: f64) -> Result<i64, String> {
    if (-INT_LIMIT..INT_LIMIT).contains(&v) {
        Ok(v as i64)
    } else {
        Err(format!("{} no cabe en un 'int'", v))
    }
}

/// Runs a native. Nothing if it is not one of these or the arguments are not valid.
pub fn call(name: &str, args: &[Value]) -> Option<Result<Value, String>> {
    let text = |s: String| Ok(Value::text(s));
    Some(match (name, args) {
        ("len", [Value::Text(s)]) => Ok(Value::Int(s.char_count() as i64)),
        ("len", [Value::List(l)]) => Ok(Value::Int(l.borrow().len() as i64)),
        ("len", [Value::Bytes(b)]) => Ok(Value::Int(b.borrow().len() as i64)),
        ("len", [Value::Map(m)]) => Ok(Value::Int(m.borrow().len() as i64)),
        ("len", [Value::Tensor(t)]) => match t.shape().first() {
            Some(n) => Ok(Value::Int(*n as i64)),
            None => Err("Un tensor de un solo número no tiene largo".into()),
        },
        ("len", [Value::Shape(s)]) => Ok(Value::Int(s.view().len() as i64)),
        ("len", [other]) => Err(format!("len() no soporta '{}'", other.type_name())),

        ("int", [Value::Int(v)]) => Ok(Value::Int(*v)),
        ("int", [Value::Float(v)]) => float_to_int(*v).map(Value::Int),
        ("int", [Value::Bool(b)]) => Ok(Value::Int(*b as i64)),
        ("int", [Value::Text(s)]) => s
            .trim()
            .parse()
            .map(Value::Int)
            .map_err(|_| format!("No se puede convertir '{}' a int", s)),
        ("int", [Value::Tensor(t)]) if t.len() == 1 => float_to_int(t.number(0)).map(Value::Int),
        ("int", [other]) => Err(format!("No se puede convertir '{}' a int", other.type_name())),

        ("float", [Value::Float(v)]) => Ok(Value::Float(*v)),
        ("float", [Value::Int(v)]) => Ok(Value::Float(*v as f64)),
        ("float", [Value::Text(s)]) => s
            .trim()
            .parse()
            .map(Value::Float)
            .map_err(|_| format!("No se puede convertir '{}' a float", s)),
        ("float", [Value::Tensor(t)]) if t.len() == 1 => Ok(Value::Float(t.number(0))),
        ("float", [other]) => Err(format!(
            "No se puede convertir '{}' a float",
            other.type_name()
        )),

        ("type_of", [v]) => text(v.type_name()),
        ("char_code", [Value::Text(s)]) => match s.chars().next() {
            Some(c) => Ok(Value::Int(c as i64)),
            None => Err("codigo() necesita un texto con al menos una letra".into()),
        },
        ("from_code", [Value::Int(n)]) => u32::try_from(*n)
            .ok()
            .and_then(char::from_u32)
            .map(Value::text)
            .ok_or_else(|| format!("{} no es el código de una letra", n)),

        ("push", [Value::List(l), v]) => {
            l.borrow_mut().push(v.clone());
            Ok(Value::Void)
        }
        ("push", [Value::Bytes(b), v]) => {
            crate::bytes::checked_byte(v).map(|v| b.borrow_mut().push(v)).map(|()| Value::Void)
        }
        ("pop", [Value::Bytes(b)]) => b
            .borrow_mut()
            .pop()
            .map(|b| Value::Int(i64::from(b)))
            .ok_or_else(|| "No se puede hacer pop() sin bytes".into()),
        ("pop", [Value::List(l)]) => l
            .borrow_mut()
            .pop()
            .ok_or_else(|| "No se puede hacer pop() en una lista vacía".into()),
        ("reverse", [Value::List(l)]) => {
            Ok(Value::list(l.borrow().iter().rev().cloned().collect()))
        }
        ("reverse", [Value::Bytes(b)]) => {
            Ok(crate::bytes::new(b.borrow().iter().rev().copied().collect()))
        }
        ("reverse", [Value::Text(s)]) => text(s.chars().rev().collect()),

        ("upper", [Value::Text(s)]) => text(s.to_uppercase()),
        ("lower", [Value::Text(s)]) => text(s.to_lowercase()),
        ("trim", [Value::Text(s)]) => Ok(Value::text(s.trim())),
        ("split", [Value::Text(s), Value::Text(sep)]) => Ok(Value::list(if sep.is_empty() {
            // Letter by letter, without the empty ends that Rust would add.
            s.chars().map(Value::text).collect()
        } else {
            s.split(sep.as_str()).map(Value::text).collect()
        })),
        ("join", [Value::List(l), Value::Text(sep)]) => {
            let mut out = String::new();
            for (i, v) in l.borrow().iter().enumerate() {
                if i > 0 {
                    out.push_str(sep);
                }
                match v {
                    Value::Text(s) => out.push_str(s),
                    other => out.push_str(&other.to_string()),
                }
            }
            text(out)
        }
        ("replace", [Value::Text(s), Value::Text(from), Value::Text(to)]) => {
            text(s.replace(from.as_str(), to))
        }
        ("contains", [Value::Text(s), Value::Text(part)]) => {
            Ok(Value::Bool(s.contains(part.as_str())))
        }
        ("contains", [Value::List(l), target]) => {
            Ok(Value::Bool(l.borrow().iter().any(|v| v.equals(target))))
        }
        ("contains", [Value::Bytes(_), target]) => {
            collections::index_of(&args[0], target).map(|at| Value::Bool(at >= 0))
        }
        ("contains", [Value::Map(m), Value::Text(k)]) => {
            Ok(Value::Bool(m.borrow().contains_key(k)))
        }
        ("starts_with", [Value::Text(s), Value::Text(p)]) => {
            Ok(Value::Bool(s.starts_with(p.as_str())))
        }
        ("ends_with", [Value::Text(s), Value::Text(p)]) => {
            Ok(Value::Bool(s.ends_with(p.as_str())))
        }

        ("keys", [map]) => collections::keys_and_values(map)
            .map(|kv| Value::list(kv.into_iter().map(|(k, _)| Value::Text(k)).collect())),
        ("values", [map]) => collections::keys_and_values(map)
            .map(|kv| Value::list(kv.into_iter().map(|(_, v)| v).collect())),
        ("remove", [from, key]) => collections::remove(from, key),
        ("slice", [v, Value::Int(start)]) => collections::slice(v, *start, None),
        ("slice", [v, Value::Int(start), Value::Int(end)]) => {
            collections::slice(v, *start, Some(*end))
        }
        ("index_of", [v, target]) => collections::index_of(v, target).map(Value::Int),
        ("range", [_, _, ..]) => Numbers::new(args).and_then(Numbers::collect_list),

        // An `int` stays exact, also beyond what a float can hold.
        ("math.floor" | "math.ceil" | "math.trunc" | "math.round", [Value::Int(v)]) => {
            Ok(Value::Int(*v))
        }
        ("math.floor", [Value::Float(v)]) => float_to_int(v.floor()).map(Value::Int),
        ("math.ceil", [Value::Float(v)]) => float_to_int(v.ceil()).map(Value::Int),
        ("math.trunc", [Value::Float(v)]) => float_to_int(*v).map(Value::Int),
        ("math.round", [Value::Float(v)]) => float_to_int(v.round()).map(Value::Int),
        ("math.round", [Value::Int(v), Value::Int(_)]) => Ok(Value::Float(*v as f64)),
        ("math.round", [Value::Float(v), Value::Int(places)]) => {
            Ok(Value::Float(round_to(*v, *places)))
        }
        ("math.abs", [Value::Int(v)]) => v
            .checked_abs()
            .map(Value::Int)
            .ok_or_else(|| "math.abs(): el resultado no cabe en un 'int'".into()),
        ("math.abs", [Value::Float(v)]) => Ok(Value::Float(v.abs())),
        ("math.min", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int(*a.min(b))),
        ("math.max", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int(*a.max(b))),

        ("bits.y", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int(a & b)),
        ("bits.o", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int(a | b)),
        ("bits.xor", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int(a ^ b)),
        ("bits.no", [Value::Int(a)]) => Ok(Value::Int(!a)),
        ("bits.izquierda" | "bits.derecha", [Value::Int(a), Value::Int(n)]) => {
            match u32::try_from(*n).ok().filter(|n| *n < 64) {
                Some(n) if name == "bits.izquierda" => Ok(Value::Int(a << n)),
                Some(n) => Ok(Value::Int(a >> n)),
                None => Err(format!("Se mueven entre 0 y 63 bits, no {}", n)),
            }
        }
        _ => return usage(name).map(|how| Err(misfit(name, args).unwrap_or_else(|| how.into()))),
    })
}

fn round_to(v: f64, places: i64) -> f64 {
    let scale = 10f64.powi(places.clamp(0, 15) as i32);
    let scaled = (v * scale).round() / scale;
    // Too large to have decimals: leave it as it is.
    if scaled.is_finite() {
        scaled
    } else {
        v
    }
}

/// The first argument that is not of the type that its native asks for.
pub fn misfit(name: &str, args: &[Value]) -> Option<String> {
    let (module, short) = name.rsplit_once('.').unwrap_or(("", name));
    let native = NATIVES.iter().find(|n| n.module == module && n.name == short)?;
    let Type::Act { params, .. } = native.ty() else {
        return None;
    };
    let (asked, given) = params.iter().zip(args).find(|(ty, v)| !fits(ty, v))?;
    let name = native.aliases.first().copied().unwrap_or(name);
    let asked = match asked {
        Type::List(_) => "list".to_string(),
        other => other.to_string(),
    };
    Some(format!("{}() requiere '{}', no '{}'", name, asked, given.type_name()))
}

fn fits(ty: &Type, v: &Value) -> bool {
    match ty {
        Type::Int => matches!(v, Value::Int(_)),
        Type::Float | Type::Number => matches!(v, Value::Int(_) | Value::Float(_)),
        Type::Bool => matches!(v, Value::Bool(_)),
        Type::Text => matches!(v, Value::Text(_)),
        Type::List(_) => matches!(v, Value::List(_)),
        Type::Map(_) => matches!(v, Value::Map(_) | Value::Shape(_)),
        _ => true,
    }
}

/// How to call the natives of this module.
fn usage(name: &str) -> Option<&'static str> {
    Some(match name {
        "len" => "len() espera 1 argumento",
        "int" => "int() espera 1 argumento",
        "float" => "float() espera 1 argumento",
        "type_of" => "type_of() espera 1 argumento",
        "char_code" => "codigo(letra) requiere 1 'text'",
        "from_code" => "caracter(codigo) requiere 1 'int'",
        "push" => "push(lista, valor) requiere una lista y un valor",
        "pop" => "pop(lista) requiere una lista",
        "reverse" => "reverse() requiere una lista o un 'text'",
        "upper" => "upper() requiere 'text'",
        "lower" => "lower() requiere 'text'",
        "trim" => "trim() requiere 'text'",
        "split" => "split(texto, separador) requiere 2 argumentos 'text'",
        "join" => "join(lista, separador) requiere una lista y un separador 'text'",
        "replace" => "replace(texto, buscar, reemplazo) requiere 3 argumentos 'text'",
        "contains" => "contains() requiere (text, text), (list, valor) o (map, clave)",
        "starts_with" => "starts_with(texto, prefijo) requiere 2 argumentos 'text'",
        "ends_with" => "ends_with(texto, sufijo) requiere 2 argumentos 'text'",
        "map" => "map(lista, accion) requiere una lista y una acción",
        "filter" => "filter(lista, condicion) requiere una lista y una acción",
        "reduce" => "reducir(lista, inicial, accion) requiere una lista, un valor y una acción",
        "sum" => "sum(lista) requiere una lista",
        "math.floor" | "math.ceil" | "math.trunc" | "math.round" | "math.abs" => {
            "Las funciones de redondeo y math.abs() requieren un número"
        }
        "range" => "rango(inicio, fin, paso) requiere números enteros",
        _ => return None,
    })
}

/// Text of a process result or file, whatever its encoding.
pub fn lossy(bytes: &[u8]) -> Text {
    String::from_utf8_lossy(bytes).into_owned().into()
}
