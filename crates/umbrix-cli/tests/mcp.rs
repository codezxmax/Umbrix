//! `umbrix mcp`: the server of the Model Context Protocol, as a client sees it.

mod sandbox;

use sandbox::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use umbrix_ast::Span;
use umbrix_eval::{stdlib, Value};

const META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"prueba","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}"#;

struct Client {
    sb: Sandbox,
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    next: usize,
}

/// `a.b.0.c`; nothing when it is not there.
fn at(value: &Value, path: &str) -> Value {
    path.split('.').fold(value.clone(), |v, key| match &v {
        Value::Map(m) => m.borrow().get(key).cloned().unwrap_or(Value::Void),
        Value::List(l) => {
            let i: usize = key.parse().unwrap();
            l.borrow().get(i).cloned().unwrap_or(Value::Void)
        }
        _ => Value::Void,
    })
}

fn quote(text: &str) -> String {
    stdlib::to_json(&Value::text(text), Span::default()).unwrap()
}

impl Client {
    fn new(options: &[&str]) -> Self {
        let sb = Sandbox::new();
        let mut child = sb
            .command(env!("CARGO_BIN_EXE_umbrix"))
            .arg("mcp")
            .args(options)
            .env("CLAVE_SECRETA", "no-debe-salir")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            sb,
            next: 0,
        }
    }

    fn send(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{}", line).unwrap();
        input.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        stdlib::parse_json(&line, Span::default()).unwrap_or_else(|_| panic!("no es JSON: {line}"))
    }

    /// Asks in the current version of the protocol.
    fn ask(&mut self, method: &str, params: &str) -> Value {
        self.next += 1;
        let comma = if params.is_empty() { "" } else { "," };
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"{method}","params":{{{META}{comma}{params}}}}}"#,
            self.next
        ));
        let answer = self.receive();
        assert_eq!(at(&answer, "id").to_string(), self.next.to_string());
        answer
    }

    /// The text and whether it failed.
    fn tool(&mut self, name: &str, args: &str) -> (String, bool) {
        let answer = self.ask("tools/call", &format!(r#""name":"{name}","arguments":{{{args}}}"#));
        assert_eq!(at(&answer, "result.resultType").to_string(), "complete", "{answer}");
        assert_eq!(at(&answer, "result.content.0.type").to_string(), "text");
        let failed = matches!(at(&answer, "result.isError"), Value::Bool(true));
        (at(&answer, "result.content.0.text").to_string(), failed)
    }

    fn with_code(&mut self, tool: &str, code: &str) -> (String, bool) {
        self.tool(tool, &format!(r#""codigo":{}"#, quote(code)))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Closing the input is how a client says goodbye.
        self.input = None;
        let _ = self.child.wait();
    }
}

#[test]
fn it_speaks_the_current_protocol() {
    let mut c = Client::new(&[]);
    let found = c.ask("server/discover", "");
    assert_eq!(at(&found, "result.supportedVersions.0").to_string(), "2026-07-28");
    assert!(matches!(at(&found, "result.capabilities.tools"), Value::Map(_)));
    assert!(matches!(at(&found, "result.ttlMs"), Value::Int(_)));
    let info = at(&found, "result._meta");
    let Value::Map(info) = info else { panic!("{found}") };
    let server = info.borrow().get("io.modelcontextprotocol/serverInfo").cloned().unwrap();
    assert_eq!(at(&server, "name").to_string(), "umbrix");

    let tools = c.ask("tools/list", "");
    assert_eq!(at(&tools, "result.tools.0.name").to_string(), "revisar");
    assert_eq!(at(&tools, "result.tools.0.inputSchema.type").to_string(), "object");

    // What is wrong has the code that the specification gives it.
    let code = |v: &Value| at(v, "error.code").to_string();
    assert_eq!(code(&c.ask("no/existe", "")), "-32601");
    assert_eq!(code(&c.ask("tools/call", r#""name":"nada""#)), "-32602");
    assert_eq!(code(&c.ask("resources/read", r#""uri":"umbrix://nada""#)), "-32602");
    c.send("esto no es json");
    assert_eq!(code(&c.receive()), "-32700");
    c.send(r#"{"jsonrpc":"2.0","id":9}"#);
    assert_eq!(code(&c.receive()), "-32600");
    let version = META.replace("2026-07-28", "1900-01-01");
    c.send(&format!(r#"{{"jsonrpc":"2.0","id":"a","method":"tools/list","params":{{{version}}}}}"#));
    let answer = c.receive();
    assert_eq!(code(&answer), "-32022");
    assert_eq!(at(&answer, "error.data.requested").to_string(), "1900-01-01");
    assert_eq!(at(&answer, "error.data.supported.0").to_string(), "2026-07-28");
    assert_eq!(at(&answer, "id").to_string(), "a");
    c.send(r#"{"jsonrpc":"2.0","id":10,"method":"tools/list"}"#);
    assert_eq!(code(&c.receive()), "-32602");
    // Notifications have no answer: the next one is of what comes after.
    c.send(r#"{"jsonrpc":"2.0","method":"notifications/algo"}"#);
    c.send("");
    assert!(matches!(at(&c.ask("tools/list", ""), "result.tools"), Value::List(_)));
}

#[test]
fn it_also_speaks_the_versions_that_begin_with_initialize() {
    let mut c = Client::new(&[]);
    for (asked, agreed) in [("2025-06-18", "2025-06-18"), ("2099-01-01", "2025-11-25")] {
        c.send(&format!(
            r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"{asked}","capabilities":{{}},"clientInfo":{{"name":"x","version":"1"}}}}}}"#
        ));
        let answer = c.receive();
        assert_eq!(at(&answer, "result.protocolVersion").to_string(), agreed);
        assert_eq!(at(&answer, "result.serverInfo.name").to_string(), "umbrix");
        assert!(at(&answer, "result.instructions").to_string().contains("umbrix://guia"));
    }
    c.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    c.send(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
    assert!(matches!(at(&c.receive(), "result"), Value::Map(_)));
    c.send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"revisar","arguments":{"codigo":"decir 1"}}}"#);
    let answer = c.receive();
    assert_eq!(at(&answer, "result.content.0.text").to_string(), "Sin errores.");
    assert!(matches!(at(&answer, "result.resultType"), Value::Void));
    c.send(r#"{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"umbrix://nada"}}"#);
    assert_eq!(at(&c.receive(), "error.code").to_string(), "-32002");
}

#[test]
fn its_tools_check_format_search_and_explain() {
    let mut c = Client::new(&[]);
    let (text, failed) = c.with_code("revisar", "fijo año = 1\nxs.append(año)\nreturn año");
    assert!(!failed && text.contains("[U0002]"), "{text}");
    assert!(text.contains("arreglo: Cambiar por 'dar' (línea 3, columna 1: `return` -> `dar`)"), "{text}");
    let answer = c.ask(
        "tools/call",
        r#""name":"revisar","arguments":{"codigo":"decir math.sqtr(2)"}"#,
    );
    let error = at(&answer, "result.structuredContent.errores.0");
    assert_eq!(at(&error, "codigo").to_string(), "U0310");
    assert_eq!(at(&error, "arreglos.0.cambios.0.texto").to_string(), "sqrt");
    let (text, _) = c.tool("revisar", r#""codigo":"dato x = 1\ndecir x","estricto":true"#);
    assert!(text.contains("[U0702]"), "{text}");

    assert_eq!(c.with_code("formatear", "fijo a=1").0, "fijo a = 1\n");
    assert!(c.with_code("formatear", "decir \"").1);
    let (text, _) = c.tool("buscar", r#""consulta":"hash a password","limite":2"#);
    assert!(text.contains("crypto.hash_password"), "{text}");
    assert!(c.tool("documentacion", r#""tema":"std/csv""#).0.contains("csv_parse"));
    assert!(c.tool("documentacion", r#""tema":"segun""#).0.contains("Elige según"));
    assert!(c.tool("documentacion", "").0.contains("std/tabla"));
    assert!(c.tool("documentacion", r#""tema":"csv_pars""#).1);
    assert!(c.tool("ejemplos", r#""tema":"bucles""#).0.starts_with("## Bucles"));
    assert!(c.tool("explicar_error", r#""codigo":"u0301""#).0.contains("Un nombre que no existe"));
    assert!(c.tool("explicar_error", r#""codigo":"U9999""#).1);
    // A wrong argument is explained, so the assistant can try again.
    for args in [r#""codig":"x""#, r#""codigo":5"#, "", r#""codigo":"","archivo":"a.urx""#] {
        assert!(c.tool("revisar", args).1, "{args}");
    }
    for uri in ["guia", "referencia", "errores", "modulos", "std/csv", "error/U0301"] {
        let answer = c.ask("resources/read", &format!(r#""uri":"umbrix://{uri}""#));
        assert!(at(&answer, "result.contents.0.text").to_string().len() > 100, "{uri}");
    }
}

#[test]
fn files_outside_its_folder_are_not_read() {
    let mut c = Client::new(&["--carpeta", "."]);
    c.sb.write("src/util.urx", "accion doble(n: int) => n * 2");
    c.sb.write("src/a b.urx", "usar \"util\"\ndecir doble(\"x\")");
    std::fs::write(c.sb.root.join("secreto.urx"), "clave = muy secreta )").unwrap();
    c.sb.write("claves.env", "CLAVE = muy secreta )");
    let (text, _) = c.tool("revisar", r#""archivo":"src/a b.urx""#);
    assert!(text.contains("--> src/a b.urx:2:13 [U0506]"), "{text}");
    for args in [
        r#""archivo":"../secreto.urx""#.to_string(),
        r#""archivo":"/etc/hostname""#.to_string(),
        format!(r#""codigo":{}"#, quote("usar \"../secreto\"")),
        // Nor the ones inside that are not programs.
        r#""archivo":"claves.env""#.to_string(),
        format!(r#""codigo":{}"#, quote("usar \"claves.env\"")),
    ] {
        let (text, failed) = c.tool("revisar", &args);
        assert!(failed && !text.contains("muy secreta"), "{args}: {text}");
    }
}

#[test]
fn programs_run_only_contained_or_with_permission() {
    // Without permission it is isolated.
    let mut c = Client::new(&[]);
    c.sb.write("datos/a b.txt", "ñandú");
    c.sb.write("util.urx", "accion doble(n: int) -> int => n * 2");
    for (code, what) in [
        ("fs.write(\"huella.txt\", \"x\")", "escribir en 'huella.txt'"),
        ("decir fs.read(\"/etc/passwd\")", "leer '/etc/passwd'"),
        ("os.run(\"git\", [\"--version\"])", "ejecutar"),
        ("http.get(\"http://127.0.0.1:9/\")", "conectarse"),
        ("http.stream(\"GET\", \"http://127.0.0.1:9/\", {})", "conectarse"),
    ] {
        let (text, _) = c.with_code("ejecutar", &format!("decir 40 + 2\n{code}"));
        assert!(text.contains("42") && text.contains("[U0826]") && text.contains(what), "{text}");
    }
    assert!(!c.sb.path("huella.txt").exists());
    // Even so it uses the modules of its project, and its tests run.
    c.sb.write("main.urx", "usar \"util\"\nusar \"std/csv\"\ndecir doble(21)");
    assert!(c.tool("ejecutar", r#""archivo":"main.urx""#).0.contains("42"));
    c.sb.write("tests/a_test.urx", "usar \"std/test\"\nusar \"../util\"\ntest_igual(\"doble\", doble(2), 4)\ntest_resumen()");
    let (text, _) = c.tool("probar", r#""archivo":"tests""#);
    assert!(text.contains("1 correctos, 0 con fallas"), "{text}");

    // The person may open some of it, and only that.
    let mut c = Client::new(&["--permitir=leer:datos", "--memoria=200MB"]);
    c.sb.write("datos/a b.txt", "ñandú");
    c.sb.write("otro.txt", "no");
    c.sb.write("main.urx", "decir fs.read(\"datos/a b.txt\")\ndecir fs.read(\"otro.txt\")");
    let (text, _) = c.tool("ejecutar", r#""archivo":"main.urx""#);
    assert!(text.contains("ñandú") && text.contains("no puede leer 'otro.txt'"), "{text}");

    let mut c = Client::new(&["--permitir-ejecutar"]);
    let (text, _) = c.tool(
        "ejecutar",
        r#""codigo":"decir os.args()\ndecir input(\"\")\ndecir os.env(\"CLAVE_SECRETA\") ?? \"nada\"\ndecir 1 / 0","entrada":"ñandú 🚀\n","argumentos":["a","b c"]"#,
    );
    for expected in ["[a, b c]", "ñandú 🚀", "nada", "[U0802] (línea 4, columna 7)"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    let (text, _) = c.tool("ejecutar", r#""codigo":"bucle mientras verdadero {}","segundos":1"#);
    assert!(text.contains("tardó más de 1 segundos"), "{text}");
    let (text, _) = c.with_code("ejecutar", "bucle mientras verdadero { decir \"mucho texto\" }");
    assert!(text.contains("demasiado texto") && text.len() < 70_000, "{}", text.len());
    assert!(c.with_code("ejecutar", "os.exit(3)").0.contains("código 3"));

    c.sb.write("tests/bien.urx", "usar \"std/test\"\ntest_igual(\"suma\", 1 + 1, 2)\ntest_resumen()");
    c.sb.write("tests/mal.urx", "usar \"std/test\"\ntest_igual(\"resta\", 1 - 1, 2)\ntest_resumen()");
    let (text, _) = c.tool("probar", r#""archivo":"tests""#);
    assert!(text.contains("2 archivo(s): 1 correctos, 1 con fallas"), "{text}");
    assert!(text.contains("[FAIL] resta"), "{text}");
}

#[test]
fn a_cancelled_program_stops_and_the_others_go_on() {
    let mut c = Client::new(&["--permitir-ejecutar"]);
    let run = |id: usize, code: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{{META},"name":"ejecutar","arguments":{{"codigo":{},"segundos":60}}}}}}"#,
            quote(code)
        )
    };
    c.send(&run(100, "bucle mientras verdadero {}"));
    c.send(&run(101, "bucle mientras verdadero {}"));
    // Quick questions do not wait for the programs.
    assert!(matches!(at(&c.ask("tools/list", ""), "result.tools"), Value::List(_)));
    c.send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":100}}"#);
    c.send(&run(102, "decir \"yo sigo\""));
    let answer = c.receive();
    assert_eq!(at(&answer, "id").to_string(), "102");
    assert!(at(&answer, "result.content.0.text").to_string().contains("yo sigo"));
    // Closing the input ends the server and the one that is still running.
}

#[test]
fn it_finds_the_ways_to_do_harm() {
    let mut c = Client::new(&[]);
    let code = "web.serve(8080, \\req => web.html(\"<p>{req.query.nombre}</p>\"))";
    let (text, failed) = c.with_code("auditar", code);
    assert!(!failed && text.contains("GRAVE  SEG-HTML  programa.urx:1:"), "{text}");
    c.sb.write("src/año nuevo.urx", code);
    c.sb.write("src/bien.urx", "decir 1");
    let (text, _) = c.tool("auditar", r#""archivo":"src""#);
    assert!(text.contains("año nuevo.urx:1:") && text.contains("2 archivo(s) revisados: 1 grave(s)"), "{text}");
    assert!(c.with_code("auditar", "decir 1").0.contains("0 grave(s)"));
    for args in [r#""archivo":"..""#, r#""archivo":"/etc""#, r#""archivo":"no""#] {
        assert!(c.tool("auditar", args).1, "{args}");
    }
    std::fs::write(c.sb.root.join("secreto.urx"), "clave = muy secreta )").unwrap();
    c.sb.write("fuera.urx", "usar \"../secreto\"");
    assert!(c.tool("auditar", r#""archivo":".""#).1);
}
