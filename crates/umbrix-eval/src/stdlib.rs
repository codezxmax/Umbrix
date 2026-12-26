use crate::collections;
use crate::datetime;
use crate::http;
use crate::limits;
use crate::native_crypto;
use crate::native_regex;
use crate::permissions;
use crate::sqlite;
use crate::native::Native;
use crate::text::{write_int, Text, Writer};
use crate::value::{Value, MAX_VALUE_DEPTH};
use crate::value_map::ValueMap;
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::rc::Rc;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use umbrix_ast::natives::{self, NATIVES};
use umbrix_ast::{codes, Diagnostic, DiagnosticKind, Span};

/// Everything in the native catalogue: global functions with their aliases, and one map per
/// module.
pub(crate) fn natives() -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let mut modules: Vec<(&str, ValueMap)> = natives::module_names()
        .into_iter()
        .map(|name| (name, ValueMap::new()))
        .collect();
    for (i, native) in NATIVES.iter().enumerate() {
        let value = match (native.module, native.name) {
            ("math", "pi") => Value::Float(std::f64::consts::PI),
            ("math", "e") => Value::Float(std::f64::consts::E),
            _ => Value::Builtin(Native::at(i)),
        };
        if native.module.is_empty() {
            for name in std::iter::once(&native.name).chain(native.aliases) {
                out.push((*name, value.clone()));
            }
        } else if let Some((_, map)) = modules.iter_mut().find(|(m, _)| *m == native.module) {
            map.insert(native.name, value);
        }
    }
    out.extend(modules.into_iter().map(|(name, map)| (name, Value::map(map))));
    out
}

fn map_value(map: ValueMap) -> Value {
    Value::Map(Rc::new(RefCell::new(map)))
}

fn list_value(items: Vec<Value>) -> Value {
    Value::List(Rc::new(RefCell::new(items)))
}

static PROGRAM_ARGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Arguments that follow the program on the command line, returned by `os.args()`.
pub fn set_program_args(args: Vec<String>) {
    *PROGRAM_ARGS.lock().unwrap() = args;
}

thread_local! {
    static RANDOM: Cell<u64> = const { Cell::new(0) };
}

/// Fast generator for games and simulations (SplitMix64). Secrets use `crypto`.
fn next_random() -> u64 {
    RANDOM.with(|state| {
        let mut seed = state.get();
        if seed == 0 {
            let mut bytes = [0u8; 8];
            // Without system randomness the clock is enough: this is not for security.
            seed = match native_crypto::fill_random(&mut bytes) {
                Ok(()) => u64::from_le_bytes(bytes),
                Err(_) => now_ms() as u64,
            };
        }
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        state.set(seed);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn call_stdlib(name: &str, args: &[Value], span: Span) -> Option<Result<Value, Diagnostic>> {
    match name {
        "math.sqrt" => Some(num_arg(args, 0, "math.sqrt", span).map(|x| Value::Float(x.sqrt()))),
        "math.tan" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.tan()))),
        "math.asin" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.asin()))),
        "math.acos" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.acos()))),
        "math.atan" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.atan()))),
        "math.sinh" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.sinh()))),
        "math.cosh" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.cosh()))),
        "math.tanh" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.tanh()))),
        "math.atan2" => Some((|| {
            let (y, x) = (num_arg(args, 0, name, span)?, num_arg(args, 1, name, span)?);
            Ok(Value::Float(y.atan2(x)))
        })()),
        "math.exp" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.exp()))),
        "math.log10" => Some(num_arg(args, 0, name, span).map(|x| Value::Float(x.log10()))),
        "math.log" => Some((|| {
            let x = num_arg(args, 0, name, span)?;
            Ok(Value::Float(match args.get(1) {
                None => x.ln(),
                Some(_) => x.ln() / num_arg(args, 1, name, span)?.ln(),
            }))
        })()),
        "math.random" => Some(Ok(Value::Float(
            (next_random() >> 11) as f64 / (1u64 << 53) as f64,
        ))),
        "math.random_int" => Some((|| {
            let (min, max) = (int_arg(args, 0, name, span)?, int_arg(args, 1, name, span)?);
            if min > max {
                return Err(runtime_error("math.random_int(min, max): min es mayor que max", span));
            }
            let size = max.wrapping_sub(min) as u64 as u128 + 1;
            let step = (u128::from(next_random()) * size) >> 64;
            Ok(Value::Int(min.wrapping_add(step as i64)))
        })()),
        "math.sin" => Some(num_arg(args, 0, "math.sin", span).map(|x| Value::Float(x.sin()))),
        "math.cos" => Some(num_arg(args, 0, "math.cos", span).map(|x| Value::Float(x.cos()))),
        "math.pow" => Some((|| {
            let a = num_arg(args, 0, "math.pow", span)?;
            let b = num_arg(args, 1, "math.pow", span)?;
            Ok(Value::Float(a.powf(b)))
        })()),
        "math.min" => Some((|| {
            let a = num_arg(args, 0, "math.min", span)?;
            let b = num_arg(args, 1, "math.min", span)?;
            Ok(Value::Float(a.min(b)))
        })()),
        "math.max" => Some((|| {
            let a = num_arg(args, 0, "math.max", span)?;
            let b = num_arg(args, 1, "math.max", span)?;
            Ok(Value::Float(a.max(b)))
        })()),

        "fs.read" => Some((|| {
            let path = text_arg(args, 0, "fs.read", span)?;
            fs::read_to_string(&path).map(Value::text).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.read('{}') falló: {}", path, e),
                    span,
                )
            })
        })()),
        "fs.write" => Some((|| {
            let path = text_arg(args, 0, "fs.write", span)?;
            let content = text_arg(args, 1, "fs.write", span)?;
            fs::write(&path, content).map(|_| Value::Void).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.write('{}') falló: {}", path, e),
                    span,
                )
            })
        })()),
        "fs.exists" => Some((|| {
            let path = text_arg(args, 0, "fs.exists", span)?;
            Ok(Value::Bool(std::path::Path::new(&path).exists()))
        })()),
        "fs.remove" => Some((|| {
            let path = text_arg(args, 0, "fs.remove", span)?;
            fs::remove_file(&path).map(|_| Value::Void).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.remove('{}') falló: {}", path, e),
                    span,
                )
            })
        })()),
        "fs.append" => Some((|| {
            let path = text_arg(args, 0, name, span)?;
            let content = text_arg(args, 1, name, span)?;
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut f| f.write_all(content.as_bytes()))
                .map(|_| Value::Void)
                .map_err(|e| runtime_error(format!("fs.append('{}') falló: {}", path, e), span))
        })()),
        "fs.replace" => Some((|| {
            let path = text_arg(args, 0, name, span)?;
            let content = text_arg(args, 1, name, span)?;
            replace_file(Path::new(&path), &content)
                .map(|_| Value::Void)
                .map_err(|e| runtime_error(format!("fs.replace('{}') falló: {}", path, e), span))
        })()),
        "fs.remove_dir" => Some((|| {
            let path = text_arg(args, 0, name, span)?;
            let fail = |e: String| runtime_error(format!("fs.remove_dir('{}') falló: {}", path, e), span);
            if !flag_arg(args, 1) {
                return fs::remove_dir(&path).map(|_| Value::Void).map_err(|e| {
                    fail(e.to_string()).with_hint(
                        "Para borrar también lo que contiene: fs.remove_dir(ruta, verdadero)",
                    )
                });
            }
            // A wrong variable must not wipe a disk or a home folder.
            let real = fs::canonicalize(&path).map_err(|e| fail(e.to_string()))?;
            let home = crate::modules::home_dir().and_then(|h| fs::canonicalize(h).ok());
            let cwd = std::env::current_dir().and_then(fs::canonicalize).ok();
            let contains = |p: &Option<std::path::PathBuf>| p.as_ref().is_some_and(|p| p.starts_with(&real));
            if real.parent().is_none() || contains(&home) || contains(&cwd) {
                return Err(fail("esa carpeta contiene tu carpeta personal o la actual".into()));
            }
            fs::remove_dir_all(&path)
                .map(|_| Value::Void)
                .map_err(|e| fail(e.to_string()))
        })()),
        "fs.mkdir" => Some((|| {
            let path = text_arg(args, 0, "fs.mkdir", span)?;
            fs::create_dir_all(&path).map(|_| Value::Void).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.mkdir('{}') falló: {}", path, e),
                    span,
                )
            })
        })()),
        "fs.copy" => Some((|| {
            let src = text_arg(args, 0, "fs.copy", span)?;
            let dst = text_arg(args, 1, "fs.copy", span)?;
            fs::copy(&src, &dst).map(|b| Value::Int(b as i64)).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.copy('{}', '{}') falló: {}", src, dst, e),
                    span,
                )
            })
        })()),
        "fs.rename" => Some((|| {
            let src = text_arg(args, 0, "fs.rename", span)?;
            let dst = text_arg(args, 1, "fs.rename", span)?;
            fs::rename(&src, &dst).map(|_| Value::Void).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.rename('{}', '{}') falló: {}", src, dst, e),
                    span,
                )
            })
        })()),
        "fs.stat" => Some((|| {
            let p_str = text_arg(args, 0, "fs.stat", span)?;
            let p = Path::new(&p_str);
            let mut m = ValueMap::new();
            m.insert(
                "name",
                Value::text(
                    p.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&p_str)
                        .to_string(),
                ),
            );
            if let Ok(meta) = fs::metadata(p) {
                m.insert("exists", Value::Bool(true));
                m.insert("is_dir", Value::Bool(meta.is_dir()));
                m.insert("is_file", Value::Bool(meta.is_file()));
                m.insert("size", Value::Int(meta.len() as i64));
            } else {
                m.insert("exists", Value::Bool(false));
                m.insert("is_dir", Value::Bool(false));
                m.insert("is_file", Value::Bool(false));
                m.insert("size", Value::Int(0));
            }
            Ok(Value::Map(Rc::new(RefCell::new(m))))
        })()),
        "fs.list" => Some((|| {
            let dir = text_arg(args, 0, "fs.list", span)?;
            let entries = fs::read_dir(&dir).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.list('{}') falló: {}", dir, e),
                    span,
                )
            })?;
            let mut list: Vec<(bool, String, Value)> = Vec::new();
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                let meta = entry.metadata().ok();
                let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                let size = meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);
                let mut m = ValueMap::new();
                m.insert("name", Value::text(name.clone()));
                m.insert(
                    "path",
                    Value::text(path.to_string_lossy().replace('\\', "/")),
                );
                m.insert("is_dir", Value::Bool(is_dir));
                m.insert("size", Value::Int(size));
                list.push((!is_dir, name.to_lowercase(), Value::Map(Rc::new(RefCell::new(m)))));
            }
            list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let out: Vec<Value> = list.into_iter().map(|(_, _, v)| v).collect();
            Ok(Value::List(Rc::new(RefCell::new(out))))
        })()),
        "fs.walk" => Some((|| {
            let dir = text_arg(args, 0, "fs.walk", span)?;
            let mut results = Vec::new();
            walk_dir(Path::new(&dir), &mut results, 0);
            Ok(Value::List(Rc::new(RefCell::new(results))))
        })()),
        "fs.read_bytes" => Some((|| {
            let path = text_arg(args, 0, "fs.read_bytes", span)?;
            let bytes = fs::read(&path).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.read_bytes('{}') falló: {}", path, e),
                    span,
                )
            })?;
            let list: Vec<Value> = bytes.into_iter().map(|b| Value::Int(b as i64)).collect();
            Ok(Value::List(Rc::new(RefCell::new(list))))
        })()),
        "fs.write_bytes" => Some((|| {
            let path = text_arg(args, 0, "fs.write_bytes", span)?;
            if let Some(Value::Bytes(data)) = args.get(1) {
                return fs::write(&path, &*data.borrow()).map(|_| Value::Void).map_err(|e| {
                    runtime_error(format!("fs.write_bytes('{}') falló: {}", path, e), span)
                });
            }
            let Some(Value::List(list)) = args.get(1) else {
                return Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "fs.write_bytes(ruta, lista_bytes) espera una lista de enteros",
                    span,
                ));
            };
            let bytes: Vec<u8> = list
                .borrow()
                .iter()
                .map(|v| match v {
                    Value::Int(i) => (*i).clamp(0, 255) as u8,
                    _ => 0,
                })
                .collect();
            fs::write(&path, bytes).map(|_| Value::Void).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("fs.write_bytes('{}') falló: {}", path, e),
                    span,
                )
            })
        })()),

        "path.join" => Some((|| {
            let a = text_arg(args, 0, "path.join", span)?;
            let b = text_arg(args, 1, "path.join", span)?;
            let joined = Path::new(&a).join(&b);
            Ok(Value::text(joined.to_string_lossy().replace('\\', "/")))
        })()),
        "path.name" => Some((|| {
            let p = text_arg(args, 0, "path.name", span)?;
            let name = Path::new(&p)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            Ok(Value::text(name))
        })()),
        "path.ext" => Some((|| {
            let p = text_arg(args, 0, "path.ext", span)?;
            let ext = Path::new(&p)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            Ok(Value::text(ext))
        })()),
        "path.parent" => Some((|| {
            let p = text_arg(args, 0, "path.parent", span)?;
            let parent = Path::new(&p)
                .parent()
                .map(|pp| pp.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            Ok(Value::text(parent))
        })()),

        "json.stringify" => Some((|| {
            let val = args.first().ok_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "json.stringify() espera 1 argumento",
                    span,
                )
            })?;
            to_json(val, span).map(Value::text)
        })()),
        "json.parse" => Some((|| {
            let raw = text_arg(args, 0, "json.parse", span)?;
            parse_json(&raw, span)
        })()),

        "time.now" => Some(Ok(Value::Int(now_ms()))),
        "time.sleep" => Some((|| {
            let ms = num_arg(args, 0, "time.sleep", span)?;
            thread::sleep(Duration::from_millis(ms.max(0.0) as u64));
            Ok(Value::Void)
        })()),
        "time.today" => Some(Ok(Value::text(datetime::format(now_ms(), "YYYY-MM-DD", true)))),
        "time.clock" => Some(Ok(Value::text(datetime::format(now_ms(), "HH:mm:ss", true)))),
        "time.iso" => Some(Ok(Value::text(
            datetime::format(now_ms(), "YYYY-MM-DD HH:mm:ss", true).replacen(' ', "T", 1) + "Z",
        ))),
        "time.format" => Some((|| {
            let ms = int_arg(args, 0, name, span)?;
            let pattern = text_arg(args, 1, name, span)?;
            Ok(Value::text(datetime::format(ms, &pattern, flag_arg(args, 2))))
        })()),
        "time.parse" => Some((|| {
            datetime::parse(&text_arg(args, 0, name, span)?)
                .map(Value::Int)
                .map_err(|e| runtime_error(e, span))
        })()),
        "time.parts" => Some((|| {
            let p = datetime::split(int_arg(args, 0, name, span)?, flag_arg(args, 1));
            Ok(map_value(
                [
                    ("anio", p.year),
                    ("mes", p.month),
                    ("dia", p.day),
                    ("hora", p.hour),
                    ("minuto", p.minute),
                    ("segundo", p.second),
                    ("dia_semana", p.weekday()),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_string(), Value::Int(v)))
                .collect(),
            ))
        })()),
        "time.make" => Some((|| {
            let Some(Value::Map(m)) = args.first() else {
                return Err(runtime_error("time.make() espera un mapa { anio, mes, dia, ... }", span));
            };
            let m = m.borrow();
            let field = |key: &str, default: i64| match m.get(key) {
                None => Ok(default),
                Some(Value::Int(v)) => Ok(*v),
                Some(_) => Err(runtime_error(format!("time.make(): '{}' debe ser int", key), span)),
            };
            let parts = datetime::Parts {
                year: field("anio", 1970)?,
                month: field("mes", 1)?,
                day: field("dia", 1)?,
                hour: field("hora", 0)?,
                minute: field("minuto", 0)?,
                second: field("segundo", 0)?,
            }
            .check()
            .map_err(|e| runtime_error(e, span))?;
            Ok(Value::Int(datetime::join(parts, flag_arg(args, 1))))
        })()),

        "csv.parse" => Some((|| {
            let source = text_arg(args, 0, name, span)?;
            let separator = match args.get(1) {
                None => ',',
                Some(_) => {
                    let s = text_arg(args, 1, name, span)?;
                    let mut chars = s.chars();
                    match (chars.next(), chars.next()) {
                        (Some(c), None) if c != '"' && c != '\n' => c,
                        _ => return Err(runtime_error("El separador debe ser un solo carácter", span)),
                    }
                }
            };
            let rows = collections::parse_csv(&source, separator)
                .into_iter()
                .map(|row| list_value(row.into_iter().map(Value::text).collect()))
                .collect();
            Ok(list_value(rows))
        })()),

        "sqlite.exec" | "sqlite.query" => Some((|| {
            let db = text_arg(args, 0, name, span)?;
            let sql = text_arg(args, 1, name, span)?;
            let params = match args.get(2) {
                None => Vec::new(),
                Some(Value::List(l)) => l.borrow().clone(),
                Some(_) => return Err(runtime_error("Los parámetros de la consulta van en una lista", span)),
            };
            if name == "sqlite.exec" {
                sqlite::exec(&db, &sql, &params).map(Value::Int)
            } else {
                sqlite::query(&db, &sql, &params).map(list_value)
            }
            .map_err(|e| runtime_error(e, span).with_code(codes::SQLITE))
        })()),

        "crypto.sha256" => Some((|| {
            let s = text_arg(args, 0, "crypto.sha256", span)?;
            Ok(Value::text(native_crypto::sha256_hex(s.as_bytes())))
        })()),
        "crypto.sha256_file" => Some((|| {
            let path = text_arg(args, 0, "crypto.sha256_file", span)?;
            let bytes = fs::read(&path).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("crypto.sha256_file('{}') falló: {}", path, e),
                    span,
                )
            })?;
            Ok(Value::text(native_crypto::sha256_hex(&bytes)))
        })()),
        "regex.is_match" => Some((|| {
            let pat = text_arg(args, 0, "regex.is_match", span)?;
            let txt = text_arg(args, 1, "regex.is_match", span)?;
            native_regex::regex_is_match(&pat, &txt)
                .map(Value::Bool)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "regex.find_all" => Some((|| {
            let pat = text_arg(args, 0, "regex.find_all", span)?;
            let txt = text_arg(args, 1, "regex.find_all", span)?;
            native_regex::regex_find_all(&pat, &txt)
                .map(|v| Value::List(Rc::new(RefCell::new(v.into_iter().map(Value::text).collect()))))
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "regex.replace" => Some((|| {
            let pat = text_arg(args, 0, "regex.replace", span)?;
            let repl = text_arg(args, 1, "regex.replace", span)?;
            let txt = text_arg(args, 2, "regex.replace", span)?;
            native_regex::regex_replace_all(&pat, &repl, &txt)
                .map(Value::text)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "regex.search" | "regex.matches" | "regex.split" => Some((|| {
            let pat = text_arg(args, 0, name, span)?;
            let txt = text_arg(args, 1, name, span)?;
            let from = args.get(2).map_or(Ok(0), |_| int_arg(args, 2, name, span))?;
            match name {
                "regex.search" => native_regex::regex_search(&pat, &txt, from),
                "regex.matches" => native_regex::regex_matches(&pat, &txt).map(list_value),
                _ => native_regex::regex_split(&pat, &txt).map(list_value),
            }
            .map_err(|e| runtime_error(e, span))
        })()),
        "crypto.b64_encode" => Some((|| {
            let s = text_arg(args, 0, "crypto.b64_encode", span)?;
            Ok(Value::text(native_crypto::base64_encode(s.as_bytes())))
        })()),
        "crypto.b64_decode" => Some((|| {
            let s = text_arg(args, 0, "crypto.b64_decode", span)?;
            native_crypto::base64_decode(&s)
                .map(Value::text)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "crypto.uuid" => Some(
            native_crypto::uuid_v4()
                .map(Value::text)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span)),
        ),
        "crypto.random_hex" => Some((|| {
            let n = num_arg(args, 0, "crypto.random_hex", span)?;
            let mut buf = vec![0u8; n.clamp(1.0, 4096.0) as usize];
            native_crypto::fill_random(&mut buf)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))?;
            Ok(Value::text(native_crypto::hex(&buf)))
        })()),
        "crypto.hash_password" => Some((|| {
            let pw = text_arg(args, 0, "crypto.hash_password", span)?;
            native_crypto::hash_password(&pw)
                .map(Value::text)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "crypto.verify_password" => Some((|| {
            let pw = text_arg(args, 0, "crypto.verify_password", span)?;
            let stored = text_arg(args, 1, "crypto.verify_password", span)?;
            Ok(Value::Bool(native_crypto::verify_password(&pw, &stored)))
        })()),

        "http.get" | "http.delete" => Some((|| {
            let url = text_arg(args, 0, name, span)?;
            send(name, &url, None, args.get(1), None, span).map(|r| Value::text(r.body))
        })()),
        "http.post" | "http.put" | "http.patch" => Some((|| {
            let url = text_arg(args, 0, name, span)?;
            let body = args.get(1).unwrap_or(&Value::Void);
            send(name, &url, Some(body), args.get(2), None, span).map(|r| Value::text(r.body))
        })()),
        "http.request" => Some((|| {
            let method = text_arg(args, 0, name, span)?;
            let url = text_arg(args, 1, name, span)?;
            let option = |key: &str| match args.get(2) {
                Some(Value::Map(m)) => m.borrow().get(key).cloned(),
                _ => None,
            };
            let timeout = match option("timeout") {
                None => None,
                Some(v) => Some(num_arg(&[v], 0, "http.request: timeout", span)?),
            };
            send(
                &format!("http.{}", method),
                &url,
                option("body").as_ref(),
                option("headers").as_ref(),
                timeout,
                span,
            )
            .map(http::Reply::into_value)
        })()),

        "web.form" => Some(
            text_arg(args, 0, name, span).map(|body| map_value(crate::web::parse_form(&body))),
        ),
        "web.html" => Some((|| {
            let body = text_arg(args, 0, "web.html", span)?;
            Ok(make_web_response(200, "text/html; charset=utf-8", body))
        })()),
        "web.text" => Some((|| {
            let body = text_arg(args, 0, "web.text", span)?;
            Ok(make_web_response(200, "text/plain; charset=utf-8", body))
        })()),
        "web.json" => Some((|| {
            let val = args.first().ok_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "web.json() espera 1 argumento",
                    span,
                )
            })?;
            Ok(make_web_response(
                200,
                "application/json; charset=utf-8",
                to_json(val, span)?,
            ))
        })()),
        "web.status" => Some((|| {
            let code = num_arg(args, 0, "web.status", span)? as i64;
            let body = args.get(1).map(|v| v.to_string()).unwrap_or_default();
            Ok(make_web_response(code, "text/plain; charset=utf-8", body))
        })()),
        "web.file" => Some((|| {
            let path = text_arg(args, 0, "web.file", span)?;
            let bytes = fs::read(&path).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("web.file('{}') falló: {}", path, e),
                    span,
                )
            })?;
            let ct = guess_mime(&path);
            Ok(match String::from_utf8(bytes) {
                Ok(content) => make_web_response(200, ct, content),
                // Binary content does not fit in a 'text': the server streams the file itself.
                Err(_) => {
                    let res = make_web_response(200, ct, String::new());
                    if let Value::Map(m) = &res {
                        m.borrow_mut().insert("file", Value::text(path));
                    }
                    res
                }
            })
        })()),
        "web.send" => Some(crate::web::send(args, span)),
        "web.close" => Some(crate::web::close(args, span)),
        "web.sse" => Some((|| {
            let Some(Value::List(chunks)) = args.first() else {
                return Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "web.sse(lista_eventos) espera una lista de textos",
                    span,
                ));
            };
            let mut body = String::new();
            for item in chunks.borrow().iter() {
                // Browsers also end a line with '\r': the rest would be another event.
                let text = item.to_string().replace("\r\n", "\n").replace('\r', "\n");
                let data = text.replace('\n', "\ndata: ");
                body.push_str(&format!("data: {}\n\n", data));
            }
            Ok(make_web_response(200, "text/event-stream; charset=utf-8", body))
        })()),

        "umbrix.recurso" => Some((|| {
            let file = text_arg(args, 0, name, span)?;
            crate::modules::resource(&file).map(Value::text).ok_or_else(|| {
                runtime_error(format!("Umbrix no incluye el archivo '{}'", file), span)
            })
        })()),
        "umbrix.nativas" => Some(Ok(list_value(
            natives().into_iter().map(|(name, _)| Value::text(name)).collect(),
        ))),
        "umbrix.recursos" => Some(Ok(list_value(
            crate::modules::resources()
                .map(|(name, _)| Value::text(*name))
                .collect(),
        ))),

        "os.env" => Some((|| {
            let key = text_arg(args, 0, "os.env", span)?;
            std::env::var(&key).map(Value::text).map_err(|_| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("La variable de entorno '{}' no está definida", key),
                    span,
                )
                .with_hint(format!("Usa un valor por defecto: os.env(\"{}\") ?? \"...\"", key))
            })
        })()),
        "os.args" => Some(Ok(list_value(
            PROGRAM_ARGS
                .lock()
                .unwrap()
                .iter()
                .cloned()
                .map(Value::text)
                .collect(),
        ))),
        "os.cwd" => Some(
            std::env::current_dir()
                .map(|p| Value::text(p.to_string_lossy().replace('\\', "/")))
                .map_err(|e| runtime_error(format!("os.cwd() falló: {}", e), span)),
        ),
        "os.name" => Some(Ok(Value::text(std::env::consts::OS.to_string()))),
        "os.run" => Some((|| {
            let program = text_arg(args, 0, name, span)?;
            let mut cmd = Command::new(&program);
            permissions::clean_env(&mut cmd);
            match args.get(1) {
                None | Some(Value::Void) => {}
                Some(Value::List(l)) => {
                    cmd.args(l.borrow().iter().map(|v| v.to_string()));
                }
                Some(_) => {
                    return Err(runtime_error(
                        "os.run(programa, argumentos, entrada): los argumentos van en una lista",
                        span,
                    ))
                }
            }
            let input = match args.get(2) {
                None | Some(Value::Void) => String::new(),
                Some(_) => text_arg(args, 2, name, span)?,
            };
            let done = run_with_input(&mut cmd, &input).map_err(|e| {
                runtime_error(format!("No se pudo ejecutar '{}': {}", program, e), span)
            })?;
            Ok(map_value(ValueMap::from([
                ("codigo", Value::Int(done.status.code().unwrap_or(-1).into())),
                ("salida", Value::Text(crate::basics::lossy(&done.stdout))),
                ("error", Value::Text(crate::basics::lossy(&done.stderr))),
            ])))
        })()),
        "os.notify" => Some((|| {
            let title = text_arg(args, 0, name, span)?;
            let message = text_arg(args, 1, name, span)?;
            notify(&title, &message)
                .map(|_| Value::Void)
                .map_err(|e| runtime_error(format!("os.notify() falló: {}", e), span))
        })()),
        "os.launch_window" => Some((|| {
            let url = text_arg(args, 0, "os.launch_window", span)?;
            let width = args.get(1).and_then(|v| match v { Value::Int(i) => Some(*i), _ => None }).unwrap_or(1180);
            let height = args.get(2).and_then(|v| match v { Value::Int(i) => Some(*i), _ => None }).unwrap_or(760);
            let app_arg = format!("--app={}", url);
            let size_arg = format!("--window-size={},{}", width, height);
            let mut browsers: Vec<String> = ["msedge", "chrome"].map(String::from).to_vec();
            if cfg!(windows) {
                for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
                    if let Ok(dir) = std::env::var(var) {
                        browsers.push(format!(r"{}\Microsoft\Edge\Application\msedge.exe", dir));
                        browsers.push(format!(r"{}\Google\Chrome\Application\chrome.exe", dir));
                    }
                }
            } else if cfg!(target_os = "macos") {
                browsers = [
                    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
                ]
                .map(String::from)
                .to_vec();
            } else {
                browsers = [
                    "google-chrome",
                    "google-chrome-stable",
                    "chromium",
                    "chromium-browser",
                    "microsoft-edge",
                ]
                .map(String::from)
                .to_vec();
            }
            let in_window = browsers.iter().find_map(|b| {
                Command::new(b)
                    .args([&app_arg, &size_arg])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()
            });
            // No Chromium-based browser: open the default one in a normal tab.
            let launched = match in_window {
                Some(child) => Ok(child),
                None if cfg!(windows) => Command::new("rundll32")
                    .args(["url.dll,FileProtocolHandler", &url])
                    .spawn(),
                None if cfg!(target_os = "macos") => Command::new("open").arg(&url).spawn(),
                None => Command::new("xdg-open")
                    .arg(&url)
                    .stderr(Stdio::null())
                    .spawn(),
            };
            match launched {
                Ok(_) => Ok(Value::Bool(true)),
                Err(e) => Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("os.launch_window() no pudo abrir ventana: {}", e),
                    span,
                )),
            }
        })()),

        _ => None,
    }
}

fn runtime_error(message: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::RuntimeError, message, span)
}

fn int_arg(args: &[Value], idx: usize, name: &str, span: Span) -> Result<i64, Diagnostic> {
    match args.get(idx) {
        Some(Value::Int(v)) => Ok(*v),
        _ => Err(runtime_error(
            format!("{}() esperaba 'int' en el argumento {}", name, idx + 1),
            span,
        )),
    }
}

/// Optional yes/no argument, `false` when missing.
fn flag_arg(args: &[Value], idx: usize) -> bool {
    matches!(args.get(idx), Some(Value::Bool(true)))
}

fn send(
    name: &str,
    url: &str,
    body: Option<&Value>,
    headers: Option<&Value>,
    timeout: Option<f64>,
    span: Span,
) -> Result<http::Reply, Diagnostic> {
    let method = name.strip_prefix("http.").unwrap_or(name);
    http::request(method, url, body, headers, timeout)
        .map_err(|e| runtime_error(format!("{}('{}') falló: {}", name, url, e), span))
}

/// Shows a desktop notification with the system's own tool. The texts travel as
/// environment variables or arguments, never as part of a script.
fn notify(title: &str, message: &str) -> Result<(), String> {
    let mut cmd;
    if cfg!(windows) {
        const TOAST: &str = "$ErrorActionPreference = 'Stop'; \
            $m = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]; \
            $x = $m::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
            $t = $x.GetElementsByTagName('text'); \
            $null = $t.Item(0).AppendChild($x.CreateTextNode($env:UMBRIX_NOTIFY_TITLE)); \
            $null = $t.Item(1).AppendChild($x.CreateTextNode($env:UMBRIX_NOTIFY_TEXT)); \
            $app = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe'; \
            $m::CreateToastNotifier($app).Show([Windows.UI.Notifications.ToastNotification]::new($x))";
        cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", TOAST])
            .env("UMBRIX_NOTIFY_TITLE", title)
            .env("UMBRIX_NOTIFY_TEXT", message);
    } else if cfg!(target_os = "macos") {
        // Where a text that starts with '-' would be an option, and there are some that run code.
        let plain = |t: &str| if t.starts_with('-') { format!("\u{200b}{t}") } else { t.into() };
        cmd = Command::new("osascript");
        cmd.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
        ])
        .args([plain(title), plain(message)]);
    } else {
        cmd = Command::new("notify-send");
        cmd.args(["--app-name=Umbrix", "--", title, message]);
    }
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub(crate) fn num_arg(args: &[Value], idx: usize, name: &str, span: Span) -> Result<f64, Diagnostic> {
    match args.get(idx) {
        Some(Value::Int(v)) => Ok(*v as f64),
        Some(Value::Float(v)) => Ok(*v),
        _ => Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            format!("{}() esperaba un número en el argumento {}", name, idx + 1),
            span,
        )),
    }
}

fn text_arg(args: &[Value], idx: usize, name: &str, span: Span) -> Result<String, Diagnostic> {
    match args.get(idx) {
        Some(Value::Text(s)) => Ok(s.to_string()),
        _ => Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            format!("{}() esperaba 'text' en el argumento {}", name, idx + 1),
            span,
        )),
    }
}

/// Runs `cmd` feeding `input` to its standard input and capturing its output.
pub(crate) fn run_with_input(cmd: &mut Command, input: &str) -> std::io::Result<Output> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let _noted = limits::Child::note(child.id());
    let stdin = child.stdin.take();
    // Written from another thread: a child that prints before reading everything
    // would otherwise deadlock with us.
    thread::scope(|s| {
        s.spawn(move || {
            if let Some(mut stdin) = stdin {
                // A child that exits early closes the pipe; its status tells the story.
                let _ = stdin.write_all(input.as_bytes());
            }
        });
        child.wait_with_output()
    })
}

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

pub fn to_json(val: &Value, span: Span) -> Result<String, Diagnostic> {
    let mut out = String::new();
    write_json(val, &mut out, &mut Vec::new())
        .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))?;
    Ok(out)
}

fn write_json_fields<'v>(
    entries: impl Iterator<Item = (&'v Text, &'v Value)>,
    out: &mut String,
    parents: &mut Vec<*const ()>,
) -> Result<(), String> {
    out.push('{');
    for (i, (k, v)) in entries.enumerate() {
        if i > 0 {
            out.push(',');
        }
        quote_json(k, out);
        out.push(':');
        write_json(v, out, parents)?;
    }
    out.push('}');
    Ok(())
}

fn write_json(val: &Value, out: &mut String, parents: &mut Vec<*const ()>) -> Result<(), String> {
    if let Some(ptr) = val.address() {
        if parents.contains(&ptr) {
            return Err("No se puede convertir a JSON un valor que se contiene a sí mismo".into());
        }
        if parents.len() >= MAX_VALUE_DEPTH {
            return Err("No se puede convertir a JSON: demasiados niveles anidados".into());
        }
        parents.push(ptr);
    }
    match val {
        Value::Int(v) => write_int(out, *v),
        // JSON has no way to write NaN or infinity.
        Value::Float(v) if !v.is_finite() => out.push_str("null"),
        Value::Float(v) => out.push_str(&v.to_string()),
        Value::Bool(b) => out.push_str(&b.to_string()),
        Value::Void
        | Value::Action(_)
        | Value::Builtin(_)
        | Value::Constructor(_)
        | Value::Task(_)
        | Value::Channel(_) => out.push_str("null"),
        // Saying nothing would lose data that looks saved.
        Value::Remote(r) => return Err(r.not_data()),
        Value::Text(s) => quote_json(s, out),
        Value::Bytes(b) => {
            let items: Vec<String> = b.borrow().iter().map(u8::to_string).collect();
            out.push_str(&format!("[{}]", items.join(",")));
        }
        Value::Tensor(t) => write_json(&crate::tensor::to_list(t), out, parents)?,
        Value::Variant(v) if v.values.is_empty() => quote_json(&v.info.name, out),
        // `Circulo(radio: 2)` is {"tipo":"Circulo","radio":2}.
        Value::Variant(v) => {
            out.push_str("{\"tipo\":");
            quote_json(&v.info.name, out);
            for (field, x) in v.info.fields.iter().zip(&v.values) {
                out.push(',');
                quote_json(&field.name, out);
                out.push(':');
                write_json(x, out, parents)?;
            }
            out.push('}');
        }
        Value::List(list) => {
            out.push('[');
            for (i, v) in list.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(v, out, parents)?;
            }
            out.push(']');
        }
        Value::Map(map) => write_json_fields(map.borrow().iter(), out, parents)?,
        Value::Shape(s) => write_json_fields(s.view().iter(), out, parents)?,
    }
    if val.address().is_some() {
        parents.pop();
    }
    Ok(())
}

pub(crate) fn quote_json(s: &str, out: &mut String) {
    out.push('"');
    // Most texts have nothing special, and go in one piece.
    let mut done = 0;
    for (i, byte) in s.bytes().enumerate() {
        if byte >= 0x20 && byte != b'"' && byte != b'\\' {
            continue;
        }
        out.push_str(&s[done..i]);
        done = i + 1;
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => out.push_str(&format!("\\u{:04x}", byte)),
        }
    }
    out.push_str(&s[done..]);
    out.push('"');
}

pub fn parse_json(src: &str, span: Span) -> Result<Value, Diagnostic> {
    let mut p = JsonParser {
        src,
        pos: 0,
        depth: 0,
        span,
    };
    p.skip_ws();
    let val = p.parse_value()?;
    p.skip_ws();
    if p.pos < src.len() {
        return Err(p.error("caracteres extra al final"));
    }
    Ok(val)
}

struct JsonParser<'s> {
    src: &'s str,
    /// In bytes, and always at the start of a character.
    pos: usize,
    depth: usize,
    span: Span,
}

impl JsonParser<'_> {
    fn error(&self, detail: &str) -> Diagnostic {
        Diagnostic::new(
            DiagnosticKind::RuntimeError,
            format!("JSON inválido: {}", detail),
            self.span,
        )
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.src.get(self.pos..self.pos + 4)?;
        if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        self.pos += 4;
        u32::from_str_radix(digits, 16).ok()
    }

    /// Reads what follows `\\u`, joining the two halves of characters such as emoji.
    fn unicode_escape(&mut self) -> Result<char, Diagnostic> {
        let first = self
            .hex4()
            .ok_or_else(|| self.error("escape '\\\\u' incompleto"))?;
        if !(0xD800..0xDC00).contains(&first) {
            return Ok(char::from_u32(first).unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        let resume = self.pos;
        if self.src[self.pos..].starts_with("\\u") {
            self.pos += 2;
            if let Some(second) = self.hex4().filter(|s| (0xDC00..0xE000).contains(s)) {
                let code = 0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                return Ok(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
        }
        self.pos = resume;
        Ok(char::REPLACEMENT_CHARACTER)
    }

    /// The first byte of the next character. Those of JSON itself have only one.
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if byte > b' ' && byte.is_ascii() {
                return;
            }
            let Some(c) = self.src[self.pos..].chars().next().filter(|c| c.is_whitespace()) else {
                return;
            };
            self.pos += c.len_utf8();
        }
    }

    fn parse_value(&mut self) -> Result<Value, Diagnostic> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.parse_string().map(Value::Text),
            Some(open @ (b'[' | b'{')) => {
                if self.depth >= MAX_VALUE_DEPTH {
                    return Err(self.error("demasiados niveles anidados"));
                }
                self.depth += 1;
                let val = if open == b'[' {
                    self.parse_array()
                } else {
                    self.parse_object()
                };
                self.depth -= 1;
                val
            }
            Some(b't') => {
                self.expect_str("true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.expect_str("false")?;
                Ok(Value::Bool(false))
            }
            Some(b'n') => {
                self.expect_str("null")?;
                Ok(Value::Void)
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => self.parse_number(),
            _ => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "JSON inválido",
                self.span,
            )),
        }
    }

    fn expect_str(&mut self, expected: &str) -> Result<(), Diagnostic> {
        if !self.src[self.pos..].starts_with(expected) {
            return Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("JSON inválido: se esperaba '{}'", expected),
                self.span,
            ));
        }
        self.pos += expected.len();
        Ok(())
    }

    fn parse_string(&mut self) -> Result<Text, Diagnostic> {
        self.pos += 1; // skip "
        let mut out = Writer::new();
        let mut start = self.pos;
        while let Some(byte) = self.peek() {
            if byte != b'"' && byte != b'\\' {
                self.pos += 1;
                continue;
            }
            let plain = &self.src[start..self.pos];
            out.push_str(plain);
            self.pos += 1;
            if byte == b'"' {
                return Ok(out.finish());
            }
            let Some(escape) = self.src[self.pos..].chars().next() else {
                break;
            };
            self.pos += escape.len_utf8();
            let c = match escape {
                '"' | '\\' | '/' => escape,
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => self.unicode_escape()?,
                other => return Err(self.error(&format!("escape desconocido '\\{}'", other))),
            };
            out.push_str(c.encode_utf8(&mut [0; 4]));
            start = self.pos;
        }
        Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            "JSON inválido: cadena sin cerrar",
            self.span,
        ))
    }

    fn parse_number(&mut self) -> Result<Value, Diagnostic> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while let Some(c) = self.peek() {
            match c {
                b'0'..=b'9' => {}
                b'.' | b'e' | b'E' => is_float = true,
                // A sign is only part of the number right after the exponent mark.
                b'+' | b'-' if matches!(self.src.as_bytes()[self.pos - 1], b'e' | b'E') => {}
                _ => break,
            }
            self.pos += 1;
        }
        let s = &self.src[start..self.pos];
        if !is_float {
            if let Ok(v) = s.parse::<i64>() {
                return Ok(Value::Int(v));
            }
        }
        // Integers beyond 64 bits are kept as decimals instead of being rejected.
        s.parse::<f64>()
            .map(Value::Float)
            .map_err(|_| self.error("número mal escrito"))
    }

    fn parse_array(&mut self) -> Result<Value, Diagnostic> {
        self.pos += 1; // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::List(Rc::new(RefCell::new(items))));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "JSON inválido: se esperaba ',' o ']'",
                        self.span,
                    ));
                }
            }
        }
        Ok(Value::List(Rc::new(RefCell::new(items))))
    }

    fn parse_object(&mut self) -> Result<Value, Diagnostic> {
        self.pos += 1; // {
        let mut map = ValueMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Map(Rc::new(RefCell::new(map))));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "JSON inválido: se esperaba clave de texto",
                    self.span,
                ));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "JSON inválido: se esperaba ':'",
                    self.span,
                ));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "JSON inválido: se esperaba ',' o '}'",
                        self.span,
                    ));
                }
            }
        }
        Ok(Value::Map(Rc::new(RefCell::new(map))))
    }
}

/// Writes a file aside and puts it in its place, so nobody ever finds half of it. It keeps
/// who can read the old one.
fn replace_file(path: &Path, content: &str) -> std::io::Result<()> {
    replace_file_with(path, |file| file.write_all(content.as_bytes()))
}

/// The same for content that is written little by little.
pub(crate) fn replace_file_with(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    // Of a link, the file it leads to is the one that changes.
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = fs::metadata(&real).ok();
    let mut random = [0u8; 8];
    native_crypto::fill_random(&mut random).map_err(std::io::Error::other)?;
    let mut fresh = real.clone().into_os_string();
    fresh.push(format!(".{}.tmp", native_crypto::hex(&random)));

    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if old.is_some() {
        // Nobody else, until it has the permissions of the old one.
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let result = options.open(&fresh).and_then(|mut file| {
        write(&mut file)?;
        if let Some(old) = &old {
            #[cfg(unix)]
            {
                use std::os::unix::fs::{fchown, MetadataExt};
                // Only an administrator can, and only then it may be of someone else.
                let _ = fchown(&file, Some(old.uid()), Some(old.gid()));
            }
            file.set_permissions(old.permissions())?;
        }
        drop(file);
        fs::rename(&fresh, &real)
    });
    if result.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    result
}

fn walk_dir(dir: &Path, out: &mut Vec<Value>, depth: usize) {
    if depth > 10 || out.len() >= 2000 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), ".git" | "target" | "node_modules") {
            continue;
        }
        // A link may lead out of the folder that a confined program can read.
        if entry.file_type().is_ok_and(|t| t.is_symlink()) && !permissions::may_read(&p) {
            continue;
        }
        if p.is_dir() {
            walk_dir(&p, out, depth + 1);
        } else {
            out.push(Value::text(p.to_string_lossy().replace('\\', "/")));
        }
    }
}

const RESPONSE_MARK: &str = "__web_response";

/// Whether a map is an answer made with `web.html` and the like. The mark is a function: data
/// that comes from outside, such as a JSON text, can never have it.
pub(crate) fn is_web_response(map: &ValueMap) -> bool {
    matches!(map.get(RESPONSE_MARK), Some(Value::Builtin(n)) if n.full_name() == "web.status")
}

fn make_web_response(status: i64, content_type: &str, body: String) -> Value {
    let mut m = ValueMap::new();
    let mark = Native::named("web.status").expect("it is in the catalogue");
    m.insert(RESPONSE_MARK, Value::Builtin(mark));
    m.insert("status", Value::Int(status));
    m.insert("content_type", Value::text(content_type.to_string()));
    m.insert("body", Value::text(body));
    Value::Map(Rc::new(RefCell::new(m)))
}

fn guess_mime(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "jpg" | "jpeg" => "image/jpeg",
        "md" | "urx" | "txt" | "rs" | "py" | "toml" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

