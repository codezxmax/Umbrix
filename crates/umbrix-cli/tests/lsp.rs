//! Tests of `umbrix lsp`: they talk to the real program the way an editor does.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use umbrix_ast::Span;
use umbrix_eval::{stdlib, Value};

mod sandbox;
use sandbox::*;

const LIMIT: Duration = Duration::from_secs(30);

fn quote(text: &str) -> String {
    stdlib::to_json(&Value::text(text), Span::default()).unwrap()
}

/// `at(v, "items.0.label")`
fn at(value: &Value, path: &str) -> Value {
    path.split('.').fold(value.clone(), |v, key| match &v {
        Value::Map(m) => m.borrow().get(key).cloned().unwrap_or(Value::Void),
        Value::List(l) => {
            let i: usize = key.parse().unwrap_or(usize::MAX);
            l.borrow().get(i).cloned().unwrap_or(Value::Void)
        }
        _ => Value::Void,
    })
}

fn text_at(value: &Value, path: &str) -> String {
    match at(value, path) {
        Value::Text(t) => t.to_string(),
        other => panic!("'{path}' no es texto: {other} en {value}"),
    }
}

fn items(value: &Value) -> Vec<Value> {
    match value {
        Value::List(l) => l.borrow().clone(),
        _ => Vec::new(),
    }
}

/// Splits a text at the mark `§`: the text without it, and its line and column.
fn mark(text: &str) -> (String, String) {
    let i = text.find('§').expect("falta la marca");
    let before = &text[..i];
    let line = before.matches('\n').count();
    let column = before.rsplit('\n').next().unwrap().encode_utf16().count();
    (
        text.replace('§', ""),
        format!(r#"{{"line":{line},"character":{column}}}"#),
    )
}

/// The text of a range, found without the code of the server.
fn slice(text: &str, range: &Value) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let offset = |p: &str| {
        let number = |k: &str| match at(range, &format!("{p}.{k}")) {
            Value::Int(n) => n as usize,
            other => panic!("posición {other}"),
        };
        let line_start: usize = text
            .split_inclusive('\n')
            .take(number("line"))
            .map(|l| l.encode_utf16().count())
            .sum();
        line_start + number("character")
    };
    String::from_utf16(&units[offset("start")..offset("end")]).unwrap()
}

/// Applies the edits of an answer to a text.
fn apply(text: &str, edits: &Value) -> String {
    let mut out: Vec<u16> = text.encode_utf16().collect();
    let mut list: Vec<(usize, usize, String)> = items(edits)
        .iter()
        .map(|e| {
            let start = {
                let up_to = format!(
                    r#"{{"start":{{"line":0,"character":0}},"end":{}}}"#,
                    stdlib::to_json(&at(e, "range.start"), Span::default()).unwrap()
                );
                let range = stdlib::parse_json(&up_to, Span::default()).unwrap();
                slice(text, &range).encode_utf16().count()
            };
            let len = slice(text, &at(e, "range")).encode_utf16().count();
            (start, start + len, text_at(e, "newText"))
        })
        .collect();
    list.sort();
    for (start, end, new) in list.into_iter().rev() {
        out.splice(start..end, new.encode_utf16());
    }
    String::from_utf16(&out).unwrap()
}

fn long_tests() -> bool {
    std::env::var_os("UMBRIX_PRUEBAS_LARGAS").is_some()
}

struct Editor {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<String>,
    next: i64,
    version: i64,
    sandbox: Sandbox,
}

impl Editor {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let mut child = sandbox
            .command(env!("CARGO_BIN_EXE_umbrix"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (sender, output) = channel();
        std::thread::spawn(move || loop {
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                if let Some(n) = line.strip_prefix("Content-Length: ") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            if sender.send(String::from_utf8(body).unwrap()).is_err() {
                return;
            }
        });
        let input = child.stdin.take();
        let mut editor = Self {
            child,
            input,
            output,
            next: 0,
            version: 0,
            sandbox,
        };
        let root = editor.uri("");
        let answer = editor.ask(
            "initialize",
            &format!(
                r#"{{"rootUri":"{root}","capabilities":{{"textDocument":{{
                    "completion":{{"completionItem":{{"snippetSupport":true}}}},
                    "signatureHelp":{{"signatureInformation":{{"parameterInformation":{{"labelOffsetSupport":true}}}}}}
                }}}}}}"#
            ),
        );
        assert_eq!(text_at(&answer, "serverInfo.name"), "umbrix");
        editor.tell("initialized", "{}");
        editor
    }

    fn uri(&self, file: &str) -> String {
        let path = self.sandbox.path("").canonicalize().unwrap().join(file);
        let path = path.to_string_lossy().replace('\\', "/");
        let path = path.trim_start_matches("//?/").trim_end_matches('/');
        let slash = if path.starts_with('/') { "" } else { "/" };
        format!("file://{slash}{}", path.replace(' ', "%20").replace(':', "%3A"))
    }

    fn send(&mut self, body: &str) {
        let input = self.input.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        input.flush().unwrap();
    }

    fn tell(&mut self, method: &str, params: &str) {
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","method":"{method}","params":{params}}}"#
        ));
    }

    fn start(&mut self, method: &str, params: &str) -> i64 {
        self.next += 1;
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"{method}","params":{params}}}"#,
            self.next
        ));
        self.next
    }

    fn receive(&mut self) -> Value {
        let body = self.output.recv_timeout(LIMIT).expect("el servidor no contesta");
        stdlib::parse_json(&body, Span::default()).unwrap()
    }

    fn answer(&mut self, id: i64) -> Value {
        loop {
            let message = self.receive();
            if matches!(at(&message, "id"), Value::Int(n) if n == id) {
                return message;
            }
        }
    }

    fn ask(&mut self, method: &str, params: &str) -> Value {
        let id = self.start(method, params);
        let message = self.answer(id);
        let error = at(&message, "error");
        assert!(matches!(error, Value::Void), "{method}: {error}");
        at(&message, "result")
    }

    fn refusal(&mut self, method: &str, params: &str) -> String {
        let id = self.start(method, params);
        let message = self.answer(id);
        text_at(&message, "error.message")
    }

    fn open(&mut self, file: &str, text: &str) {
        let uri = self.uri(file);
        self.tell(
            "textDocument/didOpen",
            &format!(
                r#"{{"textDocument":{{"uri":"{uri}","languageId":"umbrix","version":1,"text":{}}}}}"#,
                quote(text)
            ),
        );
    }

    fn change(&mut self, file: &str, text: &str) {
        self.version += 1;
        let uri = self.uri(file);
        self.tell(
            "textDocument/didChange",
            &format!(
                r#"{{"textDocument":{{"uri":"{uri}","version":{}}},"contentChanges":[{{"text":{}}}]}}"#,
                self.version,
                quote(text)
            ),
        );
    }

    /// Opens a text with a mark and returns the parameters of a request about that place.
    fn place(&mut self, file: &str, marked: &str) -> String {
        let (text, position) = mark(marked);
        self.open(file, &text);
        self.there(file, &position)
    }

    fn there(&self, file: &str, position: &str) -> String {
        let uri = self.uri(file);
        format!(r#"{{"textDocument":{{"uri":"{uri}"}},"position":{position}}}"#)
    }

    /// The next errors published for a file: what they underline and what they say.
    fn errors(&mut self, file: &str, text: &str) -> Vec<(String, String)> {
        let uri = self.uri(file);
        loop {
            let message = self.receive();
            let method = at(&message, "method").to_string();
            if method == "textDocument/publishDiagnostics"
                && text_at(&message, "params.uri") == uri
            {
                return items(&at(&message, "params.diagnostics"))
                    .iter()
                    .map(|d| (slice(text, &at(d, "range")), text_at(d, "message")))
                    .collect();
            }
        }
    }

    fn labels(&mut self, params: &str) -> Vec<String> {
        let found = self.ask("textDocument/completion", params);
        let list = match at(&found, "items") {
            Value::Void => found,
            list => list,
        };
        items(&list).iter().map(|i| text_at(i, "label")).collect()
    }

    fn hover(&mut self, params: &str) -> String {
        match self.ask("textDocument/hover", params) {
            Value::Void => String::new(),
            found => text_at(&found, "contents.value"),
        }
    }

    /// Name of the file and text of the line that a location points at.
    fn target(&self, location: &Value) -> (String, String) {
        let uri = text_at(location, "uri").replace("%20", " ").replace("%3A", ":");
        let path = uri.trim_start_matches("file://");
        let path = if path.as_bytes().get(2) == Some(&b':') { &path[1..] } else { path };
        let text = fs::read_to_string(path).unwrap();
        let Value::Int(line) = at(location, "range.start.line") else {
            panic!("{location}");
        };
        let name = Path::new(path).file_name().unwrap().to_string_lossy().to_string();
        let line = text.lines().nth(line as usize).unwrap_or_default();
        (name, line.trim().to_string())
    }

    /// Renames and returns each changed file with its new text.
    fn renamed(&mut self, params: &str, new: &str, texts: &[(&str, &str)]) -> BTreeMap<String, String> {
        let params = with_field(params, "newName", new);
        let edit = self.ask("textDocument/rename", &params);
        let mut out = BTreeMap::new();
        for (file, text) in texts {
            let changes = at(&edit, "changes");
            let Value::Map(m) = &changes else {
                panic!("{edit}");
            };
            let edits = m.borrow().get(&self.uri(file)).cloned();
            if let Some(edits) = edits {
                out.insert(file.to_string(), apply(text, &edits));
            }
        }
        out
    }
}

fn with_field(params: &str, key: &str, value: &str) -> String {
    format!(r#"{},"{key}":{}}}"#, &params[..params.len() - 1], quote(value))
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn errors_are_shown_while_typing_and_disappear() {
    let mut e = Editor::new();
    let bad = "fijo emoji = \"🚀 ñandú\"\ndecir \"🚀 {emojii}\"\naccion f() {\n fijo sobra = 1\n}\nf()\n";
    e.open("a b.urx", bad);
    assert_eq!(
        e.errors("a b.urx", bad),
        [
            ("emojii".into(), "Identificador no definido 'emojii'\n¿Quisiste decir 'emoji'?".into()),
            ("fijo sobra = 1".into(), "Variable no utilizada 'sobra'\nElimínala o renómbrala a '_sobra' si es intencional".into()),
        ]
    );
    // Many quick changes give a single answer, the one of the last text.
    for i in 0..20 {
        e.change("a b.urx", &format!("decir {i} +"));
    }
    let good = "decir 1 + 1\n";
    e.change("a b.urx", good);
    assert_eq!(e.errors("a b.urx", good), []);
    // Inside a text of several lines, and at the end of the file.
    for (text, place) in [
        ("fijo a = \"\"\"\n    ñ\n    {a1}\n\"\"\"\n", "a1"),
        ("fijo x = 1\nsi x > 0 {\n", "{"),
        ("decir (", "("),
    ] {
        e.change("a b.urx", text);
        let found = e.errors("a b.urx", text);
        assert_eq!(found[0].0, place, "{text}: {found:?}");
    }
}

#[test]
fn partial_changes_count_utf16_units() {
    let mut e = Editor::new();
    e.open("a.urx", "decir \"🚀ñ\"\nfijo x = 1\n");
    let uri = e.uri("a.urx");
    e.tell(
        "textDocument/didChange",
        &format!(
            r#"{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[
                {{"range":{{"start":{{"line":0,"character":9}},"end":{{"line":0,"character":10}}}},"text":"{{x}}{{y1}}"}},
                {{"range":{{"start":{{"line":1,"character":5}},"end":{{"line":1,"character":6}}}},"text":"y"}}
            ]}}"#
        ),
    );
    let now = "decir \"🚀{x}{y1}\"\nfijo y = 1\n";
    let wrong: Vec<String> = e.errors("a.urx", now).into_iter().map(|(t, _)| t).collect();
    assert_eq!(wrong, ["x", "y1"]);
}

#[test]
fn errors_of_a_module_follow_its_unsaved_text() {
    let mut e = Editor::new();
    e.sandbox.write("util.urx", "accion doble(n: int) -> int => n * 2\n");
    let main = "usar \"util\"\ndecir doble(2)\n";
    e.open("main.urx", main);
    assert_eq!(e.errors("main.urx", main), []);
    // The other file changes in the editor, not on the disk.
    let broken = "accion doble(n: int) -> int => n * \"x\"\n";
    e.open("util.urx", broken);
    let found = e.errors("main.urx", main);
    assert_eq!(found[0].0, "usar \"util\"");
    assert!(found[0].1.starts_with("En util.urx, línea 1: "), "{found:?}");
    let renamed = "accion triple(n: int) -> int => n * 3\n";
    e.change("util.urx", renamed);
    let found = e.errors("main.urx", main);
    assert_eq!(found[0].0, "doble");
}

#[test]
fn hover_explains_names_words_and_functions() {
    let mut e = Editor::new();
    e.sandbox.write("util.urx", "# Suma dos números.\n# Nunca falla.\naccion sumar(a: int, b: int = 1) => a + b\n");
    for (code, expected) in [
        ("usar \"util\"\ndecir su§mar(1)", "accion sumar(a: int, b: int = ...) -> int\n```\n\nSuma dos números.\nNunca falla.\n\n*util*"),
        ("fijo to§tal = 1.5", "fijo total: float"),
        ("dato x: text? = nulo\nsi x != nulo { decir x§ }", "dato x: text"),
        ("bu§cle 3 { }", "Repite"),
        ("según 1 { _ => decir 1 }", ""),
        ("decir cor§tar(\"ñ\", 0)", "accion cortar(valor: any, desde: int, hasta: int = ...)\n```\n\nParte de una lista"),
        ("decir math.sq§rt(4)", "accion math.sqrt(x: número) -> float"),
        ("decir ma§th.sqrt(4)", "Módulo `math`"),
        ("usar \"std/ma§th\"", "Librería matemática"),
        ("usar \"std/math\" como m\ndecir m.fact§orial(3)", "accion factorial(n: int) -> int"),
        ("usar \"std/math\" como m\ndecir m§.factorial(3)", "usar \"std/math\" como m"),
        ("estructura P { nombre: text }\nfijo p = P { nombre: \"a\" }\ndecir \"🚀ñ {p.nom§bre}\"", "P.nombre: text"),
        ("estructura P { nombre: text }\nfijo p = P§ { nombre: \"a\" }", "estructura P {\n    nombre: text\n}"),
        ("opciones F { C(r: float), N }\ndecir F.C§(1.0)", "F.C(r: float)"),
        ("accion f(largo: int) => largo\ndecir f(lar§go: 1)", "largo: int"),
        ("# nada aq§uí", ""),
        ("decir \"si§\"", ""),
        ("fijo m = { si§: 1 }", ""),
    ] {
        let code = if code.contains('§') { code.to_string() } else { format!("{}§{}", &code[..2], &code[2..]) };
        let place = e.place("a.urx", &code);
        let found = e.hover(&place);
        if code.starts_with("se§") {
            assert!(found.contains("Elige según"), "{code}: {found}");
        } else if expected.is_empty() {
            assert_eq!(found, "", "{code}");
        } else {
            assert!(found.contains(expected), "{code}: {found}");
        }
    }
}

#[test]
fn definitions_lead_to_other_files_and_to_the_library() {
    let mut e = Editor::new();
    e.sandbox.write("partes/util.urx", "\naccion hola() => \"hola\"\n");
    e.sandbox.write("main.urx", "");
    for (code, file, line) in [
        ("usar \"partes/util\"\ndecir ho§la()", "util.urx", "accion hola() => \"hola\""),
        ("usar \"partes/ut§il\"\n", "util.urx", ""),
        ("usar \"std/math\"\ndecir facto§rial(3)", "math.urx", "factorial(n: int)"),
        ("usar \"std/math\" como m\ndecir m.facto§rial(3)", "math.urx", "factorial(n: int)"),
    ] {
        let place = e.place("main.urx", code);
        let found = e.ask("textDocument/definition", &place);
        let (name, there) = e.target(&found);
        assert!(name == file && there.contains(line), "{code}: {name} {there}");
    }
    // In the same file, always the name itself.
    for (code, expected) in [
        ("accion f(número: int) => nú§mero", "número: int) => número"),
        ("bucle i en [1] { decir i§ }", "i en [1]"),
        ("fijo x = map([1], \\ñ => ñ§ + 1)", "ñ => ñ + 1)"),
        ("intentar { decir 1 } si_falla e1 { decir e§1 }", "e1 { decir e1 }"),
        ("intentar { fijo e = 1\ndecir e } si_falla e { decir e§ }", "e { decir e }"),
        ("opciones F { C(r: float) }\nsegun F.C(1.0) { F.C(rr) => decir r§r }", "rr) => decir rr }"),
        ("opciones F { Uno, Dos }\ndecir F.D§os", "Dos }"),
        ("contrato C { accion z(self) }\nestructura P: C§ { accion z(self) => 1 }", "C { accion z(self) }"),
        ("estructura P { x: int }\naccion f(p: P§) => p.x", "P { x: int }"),
        ("estructura P { x: int }\nfijo p = P { x§: 1 }", "x: int }"),
        ("segun [1] { [a, ...otros] => decir otr§os, _ => decir 1 }", "otros] => decir otros, _ => decir 1 }"),
        ("fijo a = 1\ndecir \"\"\"\n  ñ {a§}\n\"\"\"", "a = 1"),
        ("fijo m = { a: 1 }\nfijo { a } = m\ndecir a§", "a } = m"),
    ] {
        let (text, _) = mark(code);
        let place = e.place("main.urx", code);
        let found = e.ask("textDocument/definition", &place);
        let range = at(&found, "range");
        let mut end = text.clone();
        // From the start of the range to the end of its line.
        let to_line_end = format!(
            r#"{{"start":{},"end":{{"line":{},"character":{}}}}}"#,
            stdlib::to_json(&at(&range, "start"), Span::default()).unwrap(),
            at(&range, "start.line"),
            {
                let Value::Int(n) = at(&range, "start.line") else { panic!("{code}: {found}") };
                end = end.lines().nth(n as usize).unwrap().to_string();
                end.encode_utf16().count()
            }
        );
        let range = stdlib::parse_json(&to_line_end, Span::default()).unwrap();
        let shown = slice(&text, &range);
        assert!(shown.starts_with(expected), "{code}: {shown}");
    }
}

#[test]
fn references_include_the_whole_project() {
    let mut e = Editor::new();
    e.sandbox.write("umbrix.toml", "[project]\n");
    e.sandbox.write("a.urx", "usar \"util\"\ndecir doble(1)\ndecir \"x {doble(2)}\"");
    e.sandbox.write("b.urx", "accion doble(x) => x\ndecir doble(1)");
    e.sandbox.write("c.urx", "usar \"util\" como u\ndecir u.doble(1) + u.doble(3)");
    e.sandbox.write(".umbrix_modules/x/lib.urx", "usar \"../../util\"\ndecir doble(1)");
    let place = e.place("util.urx", "accion do§ble(n: int) -> int => n * 2\naccion otra() => doble(4)\n");
    let uri = e.uri("util.urx");
    e.sandbox.write("util.urx", "accion doble(n: int) -> int => n * 2\naccion otra() => doble(4)\n");
    let mut count = |declaration: bool| {
        let params = format!(r#"{},"context":{{"includeDeclaration":{declaration}}}}}"#, &place[..place.len() - 1]);
        let found = e.ask("textDocument/references", &params);
        let mut files: Vec<String> = items(&found).iter().map(|l| e.target(l).0).collect();
        files.sort();
        files
    };
    assert_eq!(count(false), ["a.urx", "a.urx", "c.urx", "c.urx", "util.urx"]);
    assert_eq!(count(true).len(), 6);
    let found = e.ask("textDocument/documentHighlight", &place);
    assert_eq!(items(&found).len(), 2);
    assert!(uri.ends_with("util.urx"));
}

#[test]
fn rename_changes_every_use_and_keeps_the_program_working() {
    let mut e = Editor::new();
    let util = "accion área(r: float) -> float => r * r\nestructura Caja {\n    lado: int\n    accion doble(self) -> int => self.lado * 2\n}\n";
    e.sandbox.write("util.urx", util);
    let main = "usar \"util\"\n\
        fijo caja = Caja { lado: 2 }\n\
        decir \"🚀 {área(2.0)} {caja.lado} {caja.doble()}\"\n\
        fijo m = { caja, otra: caja }\n\
        decir \"\"\"\n    ñ {caja.lado}\n\"\"\"\n\
        decir m.caja.lado\n";
    let main = main.replace("decir m.caja.lado\n", "");
    e.sandbox.write("main.urx", &main);
    let texts = [("util.urx", util), ("main.urx", main.as_str())];
    let marked = |text: &str, near: &str| text.replacen(near, &format!("{}§{}", &near[..1], &near[1..]), 1);

    // An action of another file, used inside a text.
    let place = e.place("main.urx", &main.replacen("(2.0)", "§(2.0)", 1));
    let new = e.renamed(&place, "superficie", &texts);
    assert!(new["util.urx"].starts_with("accion superficie(r: float)"));
    assert!(new["main.urx"].contains("🚀 {superficie(2.0)}"));
    // A variable whose name also is the key of a map.
    let place = e.place("main.urx", &marked(&main, "caja = Caja"));
    let new = e.renamed(&place, "cubo", &texts);
    assert_eq!(new.len(), 1);
    assert!(new["main.urx"].contains("fijo m = { caja: cubo, otra: cubo }"), "{new:?}");
    assert!(new["main.urx"].contains("    ñ {cubo.lado}"), "{new:?}");
    // A field, from its declaration.
    let place = e.place("util.urx", &marked(util, "lado: int"));
    let new = e.renamed(&place, "ancho", &texts);
    assert!(new["util.urx"].contains("ancho: int") && new["util.urx"].contains("self.ancho * 2"));
    assert_eq!(new["main.urx"].matches("ancho").count(), 3, "{new:?}");
    // A type.
    let new = e.renamed(&e.there("util.urx", r#"{"line":1,"character":12}"#), "Cubo", &texts);
    assert!(new["main.urx"].contains("Cubo { lado: 2 }"));
    for (file, text) in &new {
        e.sandbox.write(file, text);
    }
    assert!(e.sandbox.umbrix(&["run", "main.urx"]).status.success());
}

#[test]
fn rename_refuses_what_would_break_the_program() {
    let mut e = Editor::new();
    e.sandbox.write("x.urx", "");
    for (code, new, reason) in [
        ("decir le§n([1])", "largo", "'len' es parte de Umbrix"),
        ("decir math.sq§rt(4)", "raiz", "'sqrt' es parte de Umbrix"),
        ("s§i verdadero { decir 1 }", "x", "palabra de Umbrix"),
        ("usar \"std/math\"\ndecir facto§rial(3)", "f", "std/math"),
        ("fijo x§ = 1", "si", "palabra de Umbrix"),
        ("fijo x§ = 1", "a b", "no es un nombre válido"),
        ("fijo x§ = 1", "2x", "no es un nombre válido"),
        ("fijo x§ = 1\ndecir (", "y", "errores de sintaxis"),
        ("estructura P§ { x: int }", "p", "mayúscula"),
        // It would mean another thing.
        ("fijo a§ = 1\naccion f(b) => a + b", "b", "se confundirían"),
        ("fijo a§ = 1\nfijo b = 2\ndecir a + b", "b", "b"),
        ("fijo { a§ } = { a: 1 }\ndecir a", "b", "fijo b = mapa.a"),
        // Nobody knows if this `nombre` is the one of P.
        ("estructura P { nom§bre: text }\naccion f(x) => x.nombre", "n", "línea 2"),
        ("estructura P { x: int\n accion m§as(self, o) => o }", "sumar", "por su nombre"),
        ("accion f(sel§f) => 1", "yo", ""),
        ("decir \"texto§\"", "x", "Aquí no hay"),
    ] {
        if reason.is_empty() {
            continue;
        }
        let place = e.place("x.urx", code);
        let found = e.refusal("textDocument/rename", &with_field(&place, "newName", new));
        assert!(found.contains(reason), "{code} -> {new}: {found}");
    }
    let place = e.place("x.urx", "fijo uno§ = 1");
    let found = e.ask("textDocument/prepareRename", &place);
    assert_eq!(text_at(&found, "placeholder"), "uno");
}

#[test]
fn rename_of_a_method_follows_its_contract() {
    let mut e = Editor::new();
    let code = "contrato Animal {\n accion voz(self) -> text\n accion dos(self) -> text => self.voz() + self.voz()\n}\n\
        estructura Perro: Animal { accion voz(self) -> text => \"guau\" }\n\
        estructura Gato: Animal { accion voz(self) -> text => \"miau\" }\n\
        accion oir(a: Animal) => a.voz()\n\
        decir oir(Perro {}) + Gato {}.voz()\n";
    e.sandbox.write("x.urx", code);
    let place = e.place("x.urx", &code.replacen("estructura Perro: Animal { accion voz", "estructura Perro: Animal { accion v§oz", 1));
    let new = e.renamed(&place, "sonido", &[("x.urx", code)]);
    assert!(!new["x.urx"].contains("voz"), "{}", new["x.urx"]);
    assert_eq!(new["x.urx"].matches("sonido").count(), 7);
}

#[test]
fn completion_after_a_dot_works_in_unfinished_programs() {
    let mut e = Editor::new();
    e.sandbox.write("util.urx", "accion hola() => 1\naccion _oculta() => 2\nestructura Caja { x: int }\n");
    let types = "estructura Dir { calle: text }\nestructura Cliente {\n nombre: text\n dir: Dir?\n accion saludo(self) -> text => \"hola\"\n}\nopciones Figura { Circulo(radio: float), Punto }\nfijo ana = Cliente { nombre: \"Ana\", dir: nulo }\n";
    for (code, expected) in [
        ("ana.§", vec!["nombre", "dir", "saludo"]),
        ("ana.no§", vec!["nombre", "dir", "saludo"]),
        ("ana.§\ndecir 1", vec!["nombre", "dir", "saludo"]),
        ("decir \"{ana.§}\"", vec!["nombre", "dir", "saludo"]),
        ("decir len(ana.§", vec!["nombre", "dir", "saludo"]),
        ("si ana.§\ndecir 2", vec!["nombre", "dir", "saludo"]),
        ("fijo roto = (\ndecir ana.§\nfijo otro = = 1", vec!["nombre", "dir", "saludo"]),
        ("decir ana?.dir?.§", vec!["calle"]),
        ("accion f(c: Cliente) {\n si verdadero {\n  c.§\n }\n}", vec!["nombre", "dir", "saludo"]),
        ("Figura.§", vec!["Circulo", "Punto"]),
        ("accion a(f: Figura) => segun f {\n Figura.§\n}", vec!["Circulo", "Punto"]),
        ("segun Figura.Punto {\n Figura.Punto => decir 1\n Figura.§\n}", vec!["Circulo", "Punto"]),
        ("fijo c = Figura.Punto\ndecir c.§", vec!["radio"]),
        ("fijo cfg = { color: 1, \"con espacio\": 2 }\ndecir cfg.§", vec!["color"]),
        ("bits.§", vec!["y", "o", "xor", "no", "izquierda", "derecha"]),
        ("usar \"util\" como u\ndecir u.§", vec!["Caja", "hola"]),
        ("fijo n = 3.§", vec![]),
    ] {
        let place = e.place("a.urx", &format!("{types}{code}"));
        assert_eq!(e.labels(&place), expected, "{code}");
    }
}

#[test]
fn completion_offers_what_is_visible() {
    let mut e = Editor::new();
    let program = "usar \"std/csv\"\nfijo global = 1\naccion accionar(parametro: int, otro: int = 2) {\n fijo local = 1\n §\n fijo tarde = 1\n}\naccion f() { fijo ajena = 1 }\n";
    let place = e.place("a.urx", program);
    let found = e.labels(&place);
    for name in ["global", "accionar", "parametro", "local", "bucle", "segun", "len", "ordenar", "math", "csv_parse", "bucle en"] {
        assert!(found.iter().any(|l| l == name), "falta {name}");
    }
    for name in ["tarde", "ajena", "__rango", "factorial"] {
        assert!(!found.iter().any(|l| l == name), "sobra {name}");
    }
    // An action of the library brings its import.
    let code = "### Título ###\ndecir facto§";
    let place = e.place("a.urx", code);
    let answer = e.ask("textDocument/completion", &place);
    let all = items(&at(&answer, "items"));
    let found = all.iter().find(|i| text_at(i, "label") == "factorial").expect("factorial");
    assert_eq!(text_at(found, "detail"), "accion factorial(n: int) -> int");
    let new = apply(&mark(code).0, &at(found, "additionalTextEdits"));
    assert_eq!(new, "### Título ###\nusar \"std/math\"\ndecir facto");

    for (code, expected, not) in [
        ("usar \"§\"", vec!["std/math", "otro"], vec!["a"]),
        ("usar \"std/m§", vec!["std/math"], vec![]),
        ("accion f(x: §)", vec!["int", "Punto"], vec!["bucle", "len"]),
        ("accion f() -> §", vec!["text"], vec!["bucle"]),
        ("fijo x = Punto { §", vec!["x:", "y:"], vec![]),
        ("fijo x = Punto { x: 1, §", vec!["y:"], vec!["x:"]),
        ("decir reserva(§)", vec!["quien:", "noches:"], vec![]),
        ("fijo §", vec![], vec!["len"]),
        ("# comentario §", vec![], vec!["len"]),
        ("decir \"texto §", vec![], vec!["len"]),
        ("decir \"texto {§}\"", vec!["len"], vec![]),
        ("según 1 { _ => §", vec!["len"], vec![]),
    ] {
        e.sandbox.write("otro.urx", "");
        let before = if code.starts_with("usar") { "" } else { "estructura Punto { x: int, y: int }\naccion reserva(quien: text, noches: int = 1) => quien\n" };
        let place = e.place("a.urx", &format!("{before}{code}"));
        let found = e.labels(&place);
        for name in expected {
            assert!(found.iter().any(|l| l == name), "{code}: falta {name} en {found:?}");
        }
        for name in not {
            assert!(!found.iter().any(|l| l == name), "{code}: sobra {name}");
        }
    }
}

#[test]
fn signature_help_marks_the_current_parameter() {
    let mut e = Editor::new();
    let before = "# Reserva una pieza.\naccion reserva(quien: text, noches: int = 1) -> text => quien\nestructura V { x: int\n accion mas(self, otro: V, veces: int) -> V => otro }\nopciones F { C(radio: float, ñ: int) }\nfijo v = V { x: 1 }\n";
    for (code, expected) in [
        ("reserva(§", Some("quien: text")),
        ("reserva(\"a,b\", §)", Some("noches: int = ...")),
        ("reserva(noches: §", Some("noches: int = ...")),
        ("reserva(f(1, 2), §", Some("noches: int = ...")),
        ("\"ana\" |> reserva(§", Some("noches: int = ...")),
        ("v.mas(v, §", Some("veces: int")),
        ("F.C(1.0, §)", Some("ñ: int")),
        ("cortar([1, 2], §", Some("desde: int")),
        ("math.round(1.5, §", Some("decimales: int = ...")),
        ("decir \"{reserva(§)}\"", Some("quien: text")),
        ("accion nueva(§", None),
        ("decir (1 + §", None),
    ] {
        let place = e.place("a.urx", &format!("{before}{code}"));
        let found = e.ask("textDocument/signatureHelp", &place);
        let Some(expected) = expected else {
            assert!(matches!(found, Value::Void), "{code}: {found}");
            continue;
        };
        let label = text_at(&found, "signatures.0.label");
        let active = at(&found, "activeParameter");
        let place = at(&found, &format!("signatures.0.parameters.{active}.label"));
        let units: Vec<u16> = label.encode_utf16().collect();
        let (Value::Int(from), Value::Int(to)) = (at(&place, "0"), at(&place, "1")) else {
            panic!("{code}: {found}");
        };
        let shown = String::from_utf16(&units[from as usize..to as usize]).unwrap();
        assert_eq!(shown, expected, "{code}: {label}");
    }
}

#[test]
fn outline_formatting_and_fixes() {
    let mut e = Editor::new();
    let code = "fijo PI = 3\ndato n = 0\naccion f() {\n accion dentro() => 1\n}\nestructura P {\n x: int\n accion m(self) => 1\n}\ncontrato C { accion z(self) }\nopciones E { Uno, Dos(a: int) }\n";
    e.open("a.urx", code);
    let uri = e.uri("a.urx");
    let document = format!(r#"{{"textDocument":{{"uri":"{uri}"}}}}"#);
    let found = e.ask("textDocument/documentSymbol", &document);
    let names = |list: &Value| -> Vec<String> { items(list).iter().map(|s| text_at(s, "name")).collect() };
    assert_eq!(names(&found), ["PI", "n", "f", "P", "C", "E"]);
    assert_eq!(names(&at(&found, "2.children")), ["dentro"]);
    assert_eq!(names(&at(&found, "3.children")), ["x", "m"]);
    assert_eq!(names(&at(&found, "5.children")), ["Uno", "Dos"]);
    assert_eq!(slice(code, &at(&found, "3.selectionRange")), "P");

    let ugly = "fijo a = 1\r\nsi a > 0 {\r\ndecir \"🚀\"\r\n  }\r\ndecir a\r\n";
    e.change("a.urx", ugly);
    let edits = e.ask("textDocument/formatting", &document);
    assert_eq!(apply(ugly, &edits), "fijo a = 1\r\nsi a > 0 {\r\n    decir \"🚀\"\r\n}\r\ndecir a\r\n");
    e.change("a.urx", &apply(ugly, &edits));
    assert!(items(&e.ask("textDocument/formatting", &document)).is_empty());
    e.change("a.urx", "si a {\ndecir \"");
    assert!(items(&e.ask("textDocument/formatting", &document)).is_empty());

    for (code, title, fixed) in [
        ("decir \"🚀 {ord§enra([1])}\"", "Cambiar por 'ordenar'", "decir \"🚀 {ordenar([1])}\""),
        ("decir math.sq§tr(4)", "Cambiar por 'sqrt'", "decir math.sqrt(4)"),
        ("estructura P { nombre: text }\ndecir P { nombr: \"§nombr\" }", "Cambiar por 'nombre'", "estructura P { nombre: text }\ndecir P { nombre: \"nombr\" }"),
        ("fijo x: stri§ng = \"a\"", "Cambiar por 'text'", "fijo x: text = \"a\""),
        ("fijo x = 1\nx§ = 2", "Permitir cambios: declararla con 'dato'", "dato x = 1\nx = 2"),
        ("decir facto§rial(3)", "Agregar: usar \"std/math\"", "usar \"std/math\"\ndecir factorial(3)"),
        ("accion f() { dato x§ = 1\n decir x }", "Declararla con 'fijo'", "accion f() { fijo x = 1\n decir x }"),
        ("accion f() { fijo x§ = 1 }", "Marcar como no usada: '_x'", "accion f() { fijo _x = 1 }"),
        ("decir verdadero &§ falso", "Cambiar por '&&'", "decir verdadero && falso"),
    ] {
        let (text, position) = mark(code);
        e.change("a.urx", &text);
        let params = format!(r#"{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{position},"end":{position}}},"context":{{"diagnostics":[]}}}}"#);
        let actions = items(&e.ask("textDocument/codeAction", &params));
        let action = actions.iter().find(|a| text_at(a, "title") == title);
        let action = action.unwrap_or_else(|| panic!("{code}: {actions:?}"));
        let changes = at(action, "edit.changes");
        let Value::Map(m) = &changes else { panic!("{action}") };
        let edits = m.borrow().get(&uri).cloned().unwrap();
        assert_eq!(apply(&text, &edits), fixed, "{code}");
    }
}

#[test]
fn odd_messages_do_not_stop_the_server() {
    let mut e = Editor::new();
    e.send("esto no es json");
    let message = e.receive();
    assert!(text_at(&message, "error.message").contains("JSON"));
    assert!(e.refusal("no/existe", "{}").contains("no/existe"));
    assert!(e.refusal("textDocument/hover", "{}").contains("no está abierto"));
    e.tell("textDocument/didChange", "[]");
    e.tell("textDocument/didOpen", "{\"textDocument\":7}");
    e.tell("$/setTrace", "null");
    e.open("a.urx", "decir 1");
    let far = e.there("a.urx", r#"{"line":99,"character":-4}"#);
    e.ask("textDocument/hover", &far);
    // A request that is cancelled before its turn is not attended.
    let many: Vec<i64> = (0..30).map(|_| e.start("textDocument/completion", &far)).collect();
    let last = *many.last().unwrap();
    e.tell("$/cancelRequest", &format!(r#"{{"id":{last}}}"#));
    let answer = e.answer(last);
    // The server may have been quicker.
    if let Value::Int(code) = at(&answer, "error.code") {
        assert_eq!(code, -32800);
    }
    // Files that have never been saved.
    e.tell("textDocument/didOpen", r#"{"textDocument":{"uri":"untitled:Sin-1","version":1,"text":"fijo aa = 1\ndecir a"}}"#);
    let hover = e.hover(r#"{"textDocument":{"uri":"untitled:Sin-1"},"position":{"line":0,"character":6}}"#);
    assert!(hover.contains("fijo aa: int"));
    e.tell("textDocument/didOpen", r#"{"textDocument":{"uri":"untitled:Sin-2","version":1,"text":"decir aa"}}"#);
    let other = e.hover(r#"{"textDocument":{"uri":"untitled:Sin-2"},"position":{"line":0,"character":7}}"#);
    assert_eq!(other, "", "cada uno es un programa distinto");

    e.ask("shutdown", "null");
    assert!(e.refusal("textDocument/hover", &far).contains("cerrando"));
    e.tell("exit", "null");
    let deadline = Instant::now() + LIMIT;
    loop {
        if let Some(status) = e.child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(0));
            break;
        }
        assert!(Instant::now() < deadline, "el servidor no terminó");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn closing_the_editor_ends_the_server() {
    let mut e = Editor::new();
    e.input = None;
    let status = e.child.wait().unwrap();
    assert_eq!(status.code(), Some(1));
}

/// Types a real program, breaks it in many ways and asks everything everywhere.
#[test]
fn no_text_makes_the_server_fail() {
    let mut e = Editor::new();
    let source = fs::read_to_string(repo().join("tests/programas/lenguaje14.urx")).unwrap();
    let chars: Vec<char> = source.chars().collect();
    e.open("a.urx", &source);
    let uri = e.uri("a.urx");
    let mut seed = 12345u64;
    let mut random = |limit: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % limit
    };
    let mut pending = Vec::new();
    for step in 0..if long_tests() { 1500 } else { 60 } {
        // Cut, or with a piece missing or repeated.
        let (a, b) = (random(chars.len()), random(chars.len()));
        let (a, b) = (a.min(b), a.max(b));
        let text: String = match step % 3 {
            0 => chars[..b].iter().collect(),
            1 => chars[..a].iter().chain(&chars[(a + random(40)).min(chars.len())..]).collect(),
            _ => chars[..b].iter().chain(&chars[b - random(9).min(b)..]).collect(),
        };
        e.change("a.urx", &text);
        let lines = text.lines().count().max(1);
        let position = format!(r#"{{"line":{},"character":{}}}"#, random(lines), random(60));
        let place = e.there("a.urx", &position);
        for method in ["hover", "definition", "completion", "signatureHelp", "documentSymbol", "documentHighlight", "formatting"] {
            pending.push((method, e.start(&format!("textDocument/{method}"), &place)));
        }
        let rename = with_field(&place, "newName", "zz");
        pending.push(("rename", e.start("textDocument/rename", &rename)));
        let action = format!(r#"{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{position}}}}}"#);
        pending.push(("codeAction", e.start("textDocument/codeAction", &action)));
        for (method, id) in pending.drain(..) {
            let answer = e.answer(id);
            let error = at(&answer, "error.message").to_string();
            assert!(!error.contains("Error interno"), "{method} {position}: {error}\n{text}");
        }
    }
}

/// Renames, one at a time, what a program declares: it must do the same. It takes a while
/// to try every name, so that is only done when `UMBRIX_PRUEBAS_LARGAS` is set.
#[test]
fn renaming_anything_never_changes_what_a_program_does() {
    let mut e = Editor::new();
    let every = if long_tests() { 1 } else { 7 };
    let (mut tried, mut done, mut refused) = (0, 0, Vec::new());
    for name in ["lenguaje14.urx", "basico.urx", "lenguaje.urx"] {
        let text = fs::read_to_string(repo().join("tests/programas").join(name)).unwrap();
        e.sandbox.write("a.urx", &text);
        let expected = ok(e.sandbox.umbrix(&["run", "a.urx"]));
        e.open("a.urx", &text);
        let mut seen = std::collections::HashSet::new();
        for (number, line) in text.lines().enumerate() {
            let mut column = 0;
            let mut inside = false;
            for c in line.chars() {
                let starts = !inside && (c.is_alphabetic() || c == '_');
                inside = c.is_alphanumeric() || c == '_';
                let here = column;
                column += c.len_utf16();
                if !starts || !seen.insert((number, here)) {
                    continue;
                }
                tried += 1;
                if tried % every != 0 {
                    continue;
                }
                let place = e.there("a.urx", &format!(r#"{{"line":{number},"character":{here}}}"#));
                let new = if c.is_uppercase() { "Zeta9" } else { "zeta9" };
                let id = e.start("textDocument/rename", &with_field(&place, "newName", new));
                let answer = e.answer(id);
                if !matches!(at(&answer, "error"), Value::Void) {
                    let why = text_at(&answer, "error.message");
                    assert!(!why.contains("Error interno"), "{why}");
                    if !["es parte de", "palabra de", "no hay un nombre", "'self'"].iter().any(|w| why.contains(w)) {
                        refused.push(format!("{name}:{}:{here} {why}", number + 1));
                    }
                    continue;
                }
                let changes = at(&answer, "result.changes");
                let Value::Map(m) = &changes else { panic!("{answer}") };
                let edits = m.borrow().get(&e.uri("a.urx")).cloned().unwrap();
                for edit in items(&edits) {
                    // The other uses of the same name would give the same program.
                    let n = |k: &str| match at(&edit, k) {
                        Value::Int(n) => n as usize,
                        _ => unreachable!(),
                    };
                    seen.insert((n("range.start.line"), n("range.start.character")));
                }
                let changed = apply(&text, &edits);
                assert_ne!(changed, text);
                e.sandbox.write("b.urx", &changed);
                let out = e.sandbox.umbrix(&["run", "b.urx"]);
                assert!(out.status.success(), "{name}:{}:{here}\n{}", number + 1, lines(&out.stderr));
                // Programs also show the names of types, options and fields.
                let old = slice(&text, &at(&items(&edits)[0], "range"));
                let shown = lines(&out.stdout).replace(new, &old);
                assert_eq!(shown, expected, "{name}:{}:{here} {old}", number + 1);
                done += 1;
            }
        }
    }
    println!("{done} cambios, {} rechazados:\n{}", refused.len(), refused.join("\n"));
    assert!(done > 200 / every, "{done}");
}

#[test]
fn an_action_says_what_it_does_and_errors_have_their_code() {
    let mut e = Editor::new();
    let place = e.place(
        "a.urx",
        "accion saludar(nombre: text) {\n    fijo corto = trim(nombre)\n    decir \"Hola {corto}\"\n}\nsal§udar(\"Ana\")\n",
    );
    let found = e.hover(&place);
    assert!(found.contains("**Qué hace**"), "{found}");
    assert!(found.contains("1. Guarda en `corto` `nombre` sin espacios a los lados."), "{found}");
    let wrong = "accion f() {\n    return 1\n}\nf()\n";
    e.open("b.urx", wrong);
    let uri = e.uri("b.urx");
    let message = loop {
        let message = e.receive();
        if text_at(&message, "params.uri") == uri {
            break message;
        }
    };
    let error = items(&at(&message, "params.diagnostics")).remove(0);
    assert_eq!(text_at(&error, "code"), "U0002");
    let place = e.there("b.urx", r#"{"line":1,"character":11}"#);
    let params = format!(
        r#"{},"range":{{"start":{{"line":1,"character":11}},"end":{{"line":1,"character":11}}}},"context":{{"diagnostics":[]}}}}"#,
        &place[..place.len() - 1]
    );
    let actions = items(&e.ask("textDocument/codeAction", &params));
    assert_eq!(text_at(&actions[0], "title"), "Cambiar por 'dar'");
}

/// `html"<p>{nota.titulo}</p>"`: the tag is an action like any other.
#[test]
fn tagged_texts_are_understood() {
    let mut e = Editor::new();
    let util = "# Escapa todo.\naccion mia(partes: [text], valores: [any]) -> text => \"{partes}{valores}\"\n";
    e.sandbox.write("util.urx", util);
    let place = e.place("a.urx", "usar \"util\"\ndecir mi§a\"<p>{1}</p>\"");
    let hover = e.hover(&place);
    assert!(hover.contains("accion mia(partes: [text], valores: [any]) -> text") && hover.contains("Escapa todo"), "{hover}");

    // What is inside its braces is code, also in several lines.
    let place = e.place("b.urx", "usar \"util\"\nfijo nota = { titulo: 1 }\nfijo cosa = 2\ndecir mia\"\"\"\n    <p>{cos§a}</p>\n    \"\"\"\n");
    assert!(e.hover(&place).contains("cosa: int"));
    let place = e.place("c.urx", "usar \"util\"\nestructura Nota { titulo: text }\nfijo n = Nota { titulo: \"a\" }\ndecir mia\"<p>{n.§}</p>\"");
    assert!(e.labels(&place).contains(&"titulo".to_string()));

    // Renaming it changes each use.
    let main = "usar \"util\"\ndecir mia\"a{1}\" + mia\"b\"\n";
    e.sandbox.write("main.urx", main);
    let place = e.place("main.urx", "usar \"util\"\ndecir mi§a\"a{1}\" + mia\"b\"\n");
    let texts = [("main.urx", main), ("util.urx", util)];
    let changed = e.renamed(&place, "tuya", &texts);
    assert_eq!(changed["main.urx"], "usar \"util\"\ndecir tuya\"a{1}\" + tuya\"b\"\n");
    assert!(changed["util.urx"].contains("accion tuya(partes"));
}
