use crate::native_crypto;
use crate::native_regex;
use crate::value::{Env, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use umbrix_ast::{Diagnostic, DiagnosticKind, Span};

pub fn register_stdlib(env: &Rc<RefCell<Env>>) {
    let mut e = env.borrow_mut();

    // math module
    let mut math_map = HashMap::new();
    math_map.insert("pi".into(), Value::Float(std::f64::consts::PI));
    math_map.insert("e".into(), Value::Float(std::f64::consts::E));
    for f in ["sqrt", "pow", "abs", "floor", "ceil", "sin", "cos", "min", "max"] {
        math_map.insert(f.into(), Value::Builtin(format!("math.{}", f)));
    }
    e.define("math".into(), Value::Map(Rc::new(RefCell::new(math_map))), false);

    // fs module
    let mut fs_map = HashMap::new();
    for f in [
        "read",
        "write",
        "exists",
        "remove",
        "list",
        "walk",
        "stat",
        "mkdir",
        "copy",
        "rename",
        "read_bytes",
        "write_bytes",
    ] {
        fs_map.insert(f.into(), Value::Builtin(format!("fs.{}", f)));
    }
    e.define("fs".into(), Value::Map(Rc::new(RefCell::new(fs_map))), false);

    // path module
    let mut path_map = HashMap::new();
    for f in ["join", "name", "ext", "parent"] {
        path_map.insert(f.into(), Value::Builtin(format!("path.{}", f)));
    }
    e.define("path".into(), Value::Map(Rc::new(RefCell::new(path_map))), false);

    // json module
    let mut json_map = HashMap::new();
    for f in ["stringify", "parse"] {
        json_map.insert(f.into(), Value::Builtin(format!("json.{}", f)));
    }
    e.define("json".into(), Value::Map(Rc::new(RefCell::new(json_map))), false);

    // time module (native)
    let mut time_map = HashMap::new();
    for f in ["now", "sleep", "today", "iso", "clock"] {
        time_map.insert(f.into(), Value::Builtin(format!("time.{}", f)));
    }
    e.define("time".into(), Value::Map(Rc::new(RefCell::new(time_map))), false);

    // crypto module (100% native SHA-256, Base64, UUID v4)
    let mut crypto_map = HashMap::new();
    for f in ["sha256", "sha256_file", "b64_encode", "b64_decode", "uuid"] {
        crypto_map.insert(f.into(), Value::Builtin(format!("crypto.{}", f)));
    }
    e.define("crypto".into(), Value::Map(Rc::new(RefCell::new(crypto_map))), false);

    // regex module (100% native engine)
    let mut regex_map = HashMap::new();
    for f in ["is_match", "find_all", "replace"] {
        regex_map.insert(f.into(), Value::Builtin(format!("regex.{}", f)));
    }
    e.define("regex".into(), Value::Map(Rc::new(RefCell::new(regex_map))), false);

    // http module
    let mut http_map = HashMap::new();
    for f in ["get", "post", "serve"] {
        http_map.insert(f.into(), Value::Builtin(format!("http.{}", f)));
    }
    e.define("http".into(), Value::Map(Rc::new(RefCell::new(http_map))), false);

    // web module
    let mut web_map = HashMap::new();
    for f in ["html", "json", "text", "status", "file", "sse", "serve"] {
        web_map.insert(f.into(), Value::Builtin(format!("web.{}", f)));
    }
    e.define("web".into(), Value::Map(Rc::new(RefCell::new(web_map))), false);

    // os module (desktop window & env primitives)
    let mut os_map = HashMap::new();
    for f in ["env", "launch_window"] {
        os_map.insert(f.into(), Value::Builtin(format!("os.{}", f)));
    }
    e.define("os".into(), Value::Map(Rc::new(RefCell::new(os_map))), false);
}

pub fn call_stdlib(name: &str, args: &[Value], span: Span) -> Option<Result<Value, Diagnostic>> {
    match name {
        "math.sqrt" => Some(num_arg(args, 0, "math.sqrt", span).map(|x| Value::Float(x.sqrt()))),
        "math.abs" => Some(match args.first() {
            Some(Value::Int(v)) => Ok(Value::Int(v.abs())),
            Some(Value::Float(v)) => Ok(Value::Float(v.abs())),
            _ => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "math.abs() requiere un número",
                span,
            )),
        }),
        "math.floor" => Some(num_arg(args, 0, "math.floor", span).map(|x| Value::Int(x.floor() as i64))),
        "math.ceil" => Some(num_arg(args, 0, "math.ceil", span).map(|x| Value::Int(x.ceil() as i64))),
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
            fs::read_to_string(&path).map(Value::Text).map_err(|e| {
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
            let mut m = HashMap::new();
            m.insert(
                "name".into(),
                Value::Text(
                    p.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&p_str)
                        .to_string(),
                ),
            );
            if let Ok(meta) = fs::metadata(p) {
                m.insert("exists".into(), Value::Bool(true));
                m.insert("is_dir".into(), Value::Bool(meta.is_dir()));
                m.insert("is_file".into(), Value::Bool(meta.is_file()));
                m.insert("size".into(), Value::Int(meta.len() as i64));
            } else {
                m.insert("exists".into(), Value::Bool(false));
                m.insert("is_dir".into(), Value::Bool(false));
                m.insert("is_file".into(), Value::Bool(false));
                m.insert("size".into(), Value::Int(0));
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
                let mut m = HashMap::new();
                m.insert("name".into(), Value::Text(name.clone()));
                m.insert(
                    "path".into(),
                    Value::Text(path.to_string_lossy().replace('\\', "/")),
                );
                m.insert("is_dir".into(), Value::Bool(is_dir));
                m.insert("size".into(), Value::Int(size));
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
            Ok(Value::Text(joined.to_string_lossy().replace('\\', "/")))
        })()),
        "path.name" => Some((|| {
            let p = text_arg(args, 0, "path.name", span)?;
            let name = Path::new(&p)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            Ok(Value::Text(name))
        })()),
        "path.ext" => Some((|| {
            let p = text_arg(args, 0, "path.ext", span)?;
            let ext = Path::new(&p)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            Ok(Value::Text(ext))
        })()),
        "path.parent" => Some((|| {
            let p = text_arg(args, 0, "path.parent", span)?;
            let parent = Path::new(&p)
                .parent()
                .map(|pp| pp.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            Ok(Value::Text(parent))
        })()),

        "json.stringify" => Some((|| {
            let val = args.first().ok_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "json.stringify() espera 1 argumento",
                    span,
                )
            })?;
            Ok(Value::Text(to_json(val)))
        })()),
        "json.parse" => Some((|| {
            let raw = text_arg(args, 0, "json.parse", span)?;
            parse_json(&raw, span)
        })()),

        "time.now" => Some((|| {
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Ok(Value::Int(ms))
        })()),
        "time.sleep" => Some((|| {
            let ms = num_arg(args, 0, "time.sleep", span)?;
            thread::sleep(Duration::from_millis(ms.max(0.0) as u64));
            Ok(Value::Void)
        })()),
        "time.today" => Some((|| {
            let (y, m, d, _, _, _) = native_crypto::utc_date_time();
            Ok(Value::Text(format!("{:04}-{:02}-{:02}", y, m, d)))
        })()),
        "time.iso" => Some((|| {
            let (y, m, d, h, min, s) = native_crypto::utc_date_time();
            Ok(Value::Text(format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                y, m, d, h, min, s
            )))
        })()),
        "time.clock" => Some((|| {
            let (_, _, _, h, min, s) = native_crypto::utc_date_time();
            Ok(Value::Text(format!("{:02}:{:02}:{:02}", h, min, s)))
        })()),

        "crypto.sha256" => Some((|| {
            let s = text_arg(args, 0, "crypto.sha256", span)?;
            Ok(Value::Text(native_crypto::sha256_hex(s.as_bytes())))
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
            Ok(Value::Text(native_crypto::sha256_hex(&bytes)))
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
                .map(|v| Value::List(Rc::new(RefCell::new(v.into_iter().map(Value::Text).collect()))))
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "regex.replace" => Some((|| {
            let pat = text_arg(args, 0, "regex.replace", span)?;
            let repl = text_arg(args, 1, "regex.replace", span)?;
            let txt = text_arg(args, 2, "regex.replace", span)?;
            native_regex::regex_replace_all(&pat, &repl, &txt)
                .map(Value::Text)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "crypto.b64_encode" => Some((|| {
            let s = text_arg(args, 0, "crypto.b64_encode", span)?;
            Ok(Value::Text(native_crypto::base64_encode(s.as_bytes())))
        })()),
        "crypto.b64_decode" => Some((|| {
            let s = text_arg(args, 0, "crypto.b64_decode", span)?;
            native_crypto::base64_decode(&s)
                .map(Value::Text)
                .map_err(|e| Diagnostic::new(DiagnosticKind::RuntimeError, e, span))
        })()),
        "crypto.uuid" => Some(Ok(Value::Text(native_crypto::uuid_v4()))),

        "http.get" => Some((|| {
            let url = text_arg(args, 0, "http.get", span)?;
            let out = Command::new("curl")
                .args(["-sL", &url])
                .output()
                .map_err(|e| {
                    Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("http.get('{}') falló: {}", url, e),
                        span,
                    )
                })?;
            if out.status.success() {
                Ok(Value::Text(
                    String::from_utf8_lossy(&out.stdout).to_string(),
                ))
            } else {
                Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!(
                        "http.get('{}') devolvió error: {}",
                        url,
                        String::from_utf8_lossy(&out.stderr)
                    ),
                    span,
                ))
            }
        })()),

        "http.post" => Some((|| {
            let url = text_arg(args, 0, "http.post", span)?;
            let body = text_arg(args, 1, "http.post", span)?;
            let mut cmd = Command::new("curl");
            cmd.args(["-sL", "-X", "POST", "-H", "Content-Type: application/json", "-d", &body]);
            if let Some(Value::Map(headers)) = args.get(2) {
                for (k, v) in headers.borrow().iter() {
                    cmd.args(["-H", &format!("{}: {}", k, v)]);
                }
            }
            cmd.arg(&url);
            let out = cmd.output().map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("http.post('{}') falló: {}", url, e),
                    span,
                )
            })?;
            if out.status.success() {
                Ok(Value::Text(String::from_utf8_lossy(&out.stdout).to_string()))
            } else {
                Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!(
                        "http.post('{}') devolvió error: {}",
                        url,
                        String::from_utf8_lossy(&out.stderr)
                    ),
                    span,
                ))
            }
        })()),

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
                to_json(val),
            ))
        })()),
        "web.status" => Some((|| {
            let code = num_arg(args, 0, "web.status", span)? as i64;
            let body = args.get(1).map(|v| v.to_string()).unwrap_or_default();
            Ok(make_web_response(code, "text/plain; charset=utf-8", body))
        })()),
        "web.file" => Some((|| {
            let path = text_arg(args, 0, "web.file", span)?;
            let content = fs::read_to_string(&path).map_err(|e| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("web.file('{}') falló: {}", path, e),
                    span,
                )
            })?;
            let ct = guess_mime(&path);
            Ok(make_web_response(200, ct, content))
        })()),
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
                body.push_str(&format!("data: {}\n\n", item));
            }
            Ok(make_web_response(200, "text/event-stream; charset=utf-8", body))
        })()),

        "os.env" => Some((|| {
            let key = text_arg(args, 0, "os.env", span)?;
            Ok(Value::Text(std::env::var(&key).unwrap_or_default()))
        })()),
        "os.launch_window" => Some((|| {
            let url = text_arg(args, 0, "os.launch_window", span)?;
            let width = args.get(1).and_then(|v| match v { Value::Int(i) => Some(*i), _ => None }).unwrap_or(1180);
            let height = args.get(2).and_then(|v| match v { Value::Int(i) => Some(*i), _ => None }).unwrap_or(760);
            let app_arg = format!("--app={}", url);
            let size_arg = format!("--window-size={},{}", width, height);
            let launched = Command::new("msedge")
                .args([&app_arg, &size_arg])
                .spawn()
                .or_else(|_| {
                    Command::new(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")
                        .args([&app_arg, &size_arg])
                        .spawn()
                })
                .or_else(|_| {
                    Command::new("chrome")
                        .args([&app_arg, &size_arg])
                        .spawn()
                })
                .or_else(|_| Command::new("cmd").args(["/C", "start", "", &url]).spawn());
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

fn num_arg(args: &[Value], idx: usize, name: &str, span: Span) -> Result<f64, Diagnostic> {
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
        Some(Value::Text(s)) => Ok(s.clone()),
        _ => Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            format!("{}() esperaba 'text' en el argumento {}", name, idx + 1),
            span,
        )),
    }
}

pub fn to_json(val: &Value) -> String {
    match val {
        Value::Int(v) => v.to_string(),
        Value::Float(v) => v.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Void => "null".to_string(),
        Value::Text(s) => format!("\"{}\"", escape_json(s)),
        Value::List(list) => {
            let items: Vec<String> = list.borrow().iter().map(to_json).collect();
            format!("[{}]", items.join(","))
        }
        Value::Map(map) => {
            let map = map.borrow();
            let mut entries: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", escape_json(k), to_json(v)))
                .collect();
            entries.sort();
            format!("{{{}}}", entries.join(","))
        }
        Value::Shape(s) => {
            let fields = s.fields.borrow();
            let mut entries: Vec<String> = fields
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", escape_json(k), to_json(v)))
                .collect();
            entries.sort();
            format!("{{{}}}", entries.join(","))
        }
        Value::Action(_) | Value::Builtin(_) => "null".to_string(),
    }
}

fn escape_json(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn parse_json(src: &str, span: Span) -> Result<Value, Diagnostic> {
    let mut p = JsonParser {
        chars: src.chars().collect(),
        pos: 0,
        span,
    };
    p.skip_ws();
    let val = p.parse_value()?;
    p.skip_ws();
    if p.pos < p.chars.len() {
        return Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            "JSON inválido: caracteres extra al final",
            span,
        ));
    }
    Ok(val)
}

struct JsonParser {
    chars: Vec<char>,
    pos: usize,
    span: Span,
}

impl JsonParser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self) -> Result<Value, Diagnostic> {
        self.skip_ws();
        match self.peek() {
            Some('"') => self.parse_string().map(Value::Text),
            Some('[') => self.parse_array(),
            Some('{') => self.parse_object(),
            Some('t') => {
                self.expect_str("true")?;
                Ok(Value::Bool(true))
            }
            Some('f') => {
                self.expect_str("false")?;
                Ok(Value::Bool(false))
            }
            Some('n') => {
                self.expect_str("null")?;
                Ok(Value::Void)
            }
            Some(c) if c == '-' || c.is_ascii_digit() => self.parse_number(),
            _ => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "JSON inválido",
                self.span,
            )),
        }
    }

    fn expect_str(&mut self, expected: &str) -> Result<(), Diagnostic> {
        for ch in expected.chars() {
            if self.peek() == Some(ch) {
                self.pos += 1;
            } else {
                return Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("JSON inválido: se esperaba '{}'", expected),
                    self.span,
                ));
            }
        }
        Ok(())
    }

    fn parse_string(&mut self) -> Result<String, Diagnostic> {
        self.pos += 1; // skip "
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '"' {
                return Ok(out);
            }
            if c == '\\' {
                match self.peek() {
                    Some('"') => {
                        self.pos += 1;
                        out.push('"');
                    }
                    Some('\\') => {
                        self.pos += 1;
                        out.push('\\');
                    }
                    Some('n') => {
                        self.pos += 1;
                        out.push('\n');
                    }
                    Some('r') => {
                        self.pos += 1;
                        out.push('\r');
                    }
                    Some('t') => {
                        self.pos += 1;
                        out.push('\t');
                    }
                    Some(other) => {
                        self.pos += 1;
                        out.push(other);
                    }
                    None => break,
                }
            } else {
                out.push(c);
            }
        }
        Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            "JSON inválido: cadena sin cerrar",
            self.span,
        ))
    }

    fn parse_number(&mut self) -> Result<Value, Diagnostic> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                self.pos += 1;
            } else if c == '.' || c == 'e' || c == 'E' {
                is_float = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        let s: String = self.chars[start..self.pos].iter().collect();
        if is_float {
            s.parse::<f64>()
                .map(Value::Float)
                .map_err(|_| Diagnostic::new(DiagnosticKind::RuntimeError, "Número JSON inválido", self.span))
        } else {
            s.parse::<i64>()
                .map(Value::Int)
                .map_err(|_| Diagnostic::new(DiagnosticKind::RuntimeError, "Número JSON inválido", self.span))
        }
    }

    fn parse_array(&mut self) -> Result<Value, Diagnostic> {
        self.pos += 1; // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Value::List(Rc::new(RefCell::new(items))));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some(']') => {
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
        let mut map = HashMap::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Value::Map(Rc::new(RefCell::new(map))));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some('"') {
                return Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "JSON inválido: se esperaba clave de texto",
                    self.span,
                ));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(':') {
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
                Some(',') => {
                    self.pos += 1;
                }
                Some('}') => {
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
        if p.is_dir() {
            walk_dir(&p, out, depth + 1);
        } else {
            out.push(Value::Text(p.to_string_lossy().replace('\\', "/")));
        }
    }
}

fn make_web_response(status: i64, content_type: &str, body: String) -> Value {
    let mut m = HashMap::new();
    m.insert("__web_response".into(), Value::Bool(true));
    m.insert("status".into(), Value::Int(status));
    m.insert("content_type".into(), Value::Text(content_type.to_string()));
    m.insert("body".into(), Value::Text(body));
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
        "jpg" | "jpeg" => "image/jpeg",
        "md" | "urx" | "txt" | "rs" | "py" | "toml" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

