//! End-to-end tests of the commands that help to write programs: test, perfil, repl, new
//! and the ones of packages.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

mod sandbox;
use sandbox::*;

const SUITE: &str = "usar \"std/test\"\nusar \"../src/calculo\"\ntest_igual(\"suma\", sumar(1, 1), 2)\ntest_resumen()\n";
const MODULE: &str = "accion sumar(a: int, b: int) -> int {\n    si a < 0 {\n        decir \"negativo\"\n        dar 0\n    }\n    dar a + b\n}\naccion doble(x: int) => x * 2\n";

// ---------- umbrix test ----------

#[test]
fn coverage_tells_which_lines_no_test_runs() {
    let sb = Sandbox::new();
    sb.write("src/calculo.urx", MODULE);
    sb.write("src/olvidado.urx", "accion f() {\n    dar 1\n}\n");
    sb.write("tests/a_test.urx", SUITE);
    sb.write("tests/b_test.urx", "usar \"../src/calculo\"\nsi sumar(-1, 1) != 0 { fallar(\"mal\") }\nos.exit(0)\n");
    let out = ok(sb.umbrix(&["test", "--cobertura"]));
    assert!(out.contains("2 archivo(s): 2 correctos, 0 con fallas"), "{out}");
    assert!(out.contains("  80 %  src/calculo.urx   sin probar: 8\n"), "{out}");
    assert!(out.contains("   0 %  src/olvidado.urx  ninguna prueba lo usa\n"), "{out}");
    assert!(out.contains("  66 %  en total"), "{out}");
    // Neither the tests nor the library are the code to test.
    assert!(!out.contains("_test.urx  ") && !out.contains("std/"), "{out}");
    let out = ok(sb.umbrix(&["test", "--cobertura", "--filtro", "A_TEST"]));
    assert!(out.contains("1 archivo(s)") && out.contains("sin probar: 3-4, 8"), "{out}");
}

#[test]
fn every_statement_of_a_whole_program_is_seen() {
    let sb = Sandbox::new();
    let program = fs::read_to_string(repo().join("tests/programas/lenguaje14.urx")).unwrap();
    // As a module, it is the code to test and not the test.
    sb.write("src/todo.urx", &program);
    sb.write("tests/t.urx", "usar \"../src/todo\"\n");
    let out = ok(sb.umbrix(&["test", "--cobertura"]));
    let line = out.lines().find(|l| l.contains("src/todo.urx")).expect(&out);
    let percent: usize = line.trim().split(' ').next().unwrap().parse().unwrap();
    assert!(percent >= 97, "{line}");
}

#[test]
fn tests_run_at_the_same_time_and_are_shown_in_order() {
    let sb = Sandbox::new();
    for i in 0..4 {
        let wait = 900 - i * 200;
        sb.write(&format!("tests/t{i}.urx"), &format!("time.sleep({wait})\n"));
    }
    let start = Instant::now();
    let out = ok(sb.umbrix(&["test", "--hilos", "4"]));
    // One after another they would take 2.4 seconds.
    assert!(start.elapsed() < Duration::from_millis(2100), "{:?}", start.elapsed());
    let names: Vec<&str> = out
        .lines()
        .filter(|l| l.contains("[OK]"))
        .map(|l| &l[l.find(".urx").unwrap() - 2..][..2])
        .collect();
    assert_eq!(names, ["t0", "t1", "t2", "t3"]);
    let e = err(sb.umbrix(&["test", "--filtro", "zzz"]));
    assert!(e.contains("contiene 'zzz'"), "{e}");
    assert!(err(sb.umbrix(&["test", "--hilo"])).contains("Opción desconocida"));
}

/// The lines that a program prints, as they come.
fn follow(child: &mut std::process::Child) -> Receiver<String> {
    let (sender, lines) = channel();
    let out = BufReader::new(child.stdout.take().unwrap());
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

fn wait_for(lines: &Receiver<String>, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = lines
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("no apareció '{text}'"));
        if line.contains(text) {
            return;
        }
    }
}

#[test]
fn watching_repeats_the_tests_after_each_change() {
    let sb = Sandbox::new();
    sb.write("src/calculo.urx", MODULE);
    sb.write("tests/a_test.urx", SUITE);
    let mut child = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .args(["test", "--vigilar"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = follow(&mut child);
    wait_for(&lines, "1 correctos");
    wait_for(&lines, "Esperando cambios");
    std::thread::sleep(Duration::from_millis(50));
    sb.write("src/calculo.urx", &MODULE.replace("a + b", "a - b"));
    wait_for(&lines, "Cambió src/calculo.urx");
    wait_for(&lines, "1 con fallas");
    let _ = child.kill();
    let _ = child.wait();
}

// ---------- umbrix perfil ----------

#[test]
fn profile_shows_where_the_time_goes() {
    let sb = Sandbox::new();
    sb.write("lib/lento.urx", "accion dormir(ms: int) => time.sleep(ms)\n");
    sb.write(
        "main.urx",
        "usar \"lib/lento\"\nusar \"std/math\"\naccion trabajar() {\n    bucle 3 { dormir(30) }\n    dar factorial(4)\n}\ndecir trabajar()\ndecir os.args()\nos.exit(3)\n",
    );
    let out = sb.umbrix(&["perfil", "main.urx", "uno"]);
    assert_eq!(out.status.code(), Some(3));
    let text = lines(&out.stdout);
    assert!(text.starts_with("24\n[uno]\n"), "{text}");
    let rows: Vec<Vec<&str>> = text
        .lines()
        .skip_while(|l| !l.contains("Propio"))
        .skip(1)
        .map(|l| l.split_whitespace().collect())
        .collect();
    // Own time, share, total time, calls, name and place.
    let row = |name: &str| rows.iter().find(|r| r.get(4) == Some(&name)).expect(name);
    let number = |s: &str| s.parse::<f64>().unwrap();
    assert_eq!(rows[0][4], "dormir");
    assert_eq!(row("dormir")[3], "3");
    assert_eq!(row("dormir")[5], "(lib/lento.urx:1)");
    assert!(number(row("dormir")[0]) >= 90.0);
    let work = row("trabajar");
    assert!(number(work[2]) >= 90.0 && number(work[0]) < number(work[2]), "{text}");
    assert_eq!(work[5], "(main.urx:3)");
    assert!(row("factorial")[5].starts_with("(std/math.urx:"), "{text}");
    assert!(text.contains("(fuera de las acciones)"));
}

// ---------- umbrix depurar ----------

#[test]
fn debugger_walks_through_a_program() {
    let sb = Sandbox::new();
    sb.write(
        "util.urx",
        "# Dobla.\nfijo tasa = 2\naccion doble(n: int) -> int {\n    fijo r = n * tasa\n    dar r\n}\n",
    );
    sb.write(
        "main.urx",
        r#"usar "util"
usar "std/math" como m
estructura Caja { total: int }
fijo caja = Caja { total: 1 }
dato lista = []
bucle i en 1..=3 {
    fijo x = doble(i)
    push(lista, x); decir x
}
accion exterior(base: int) {
    fijo extra = 5
    fijo f = \y {
        fijo suma = y + extra
        dar suma + base
    }
    dar f(10)
}
decir exterior(100)
decir m.factorial(3)
"#,
    );
    let session = |orders: &str| {
        let mut child = sb
            .command(env!("CARGO_BIN_EXE_umbrix"))
            .args(["depurar", "main.urx"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let typed = orders.replace(',', "\n") + "\n";
        child
            .stdin
            .take()
            .unwrap()
            .write_all(typed.as_bytes())
            .unwrap();
        ok(child.wait_with_output().unwrap())
    };
    /// The places where it stopped.
    fn stops(text: &str) -> Vec<&str> {
        let places = text.lines().map(|l| l.trim_start_matches("depurar> "));
        places
            .filter(|l| l.contains(".urx:") && !l.contains(' '))
            .collect()
    }
    // Declarations and the library are not stops, and a line with two things is one.
    let text = session("s,s,s,s,s,s,s,s");
    let expected = [
        "util.urx:2", "main.urx:4", "main.urx:5", "main.urx:6", "main.urx:7", "main.urx:8",
        "main.urx:7", "main.urx:8", "main.urx:7",
    ];
    assert_eq!(stops(&text), expected, "{text}");
    assert!(text.ends_with("\n6\n115\n6\nEl programa terminó.\n"), "{text}");
    // Into an action, its caller and out of it.
    let text = session("s,s,s,s,e,pila,p n * tasa,f,c");
    assert_eq!(stops(&text)[5..], ["util.urx:4", "main.urx:8"], "{text}");
    assert!(text.contains("  doble  util.urx:4\n  (programa)  main.urx:7\n"), "{text}");
    assert!(text.contains("depurar> 2\n"), "{text}");
    // A breakpoint inside a closure sees every variable; one in a loop stops each time.
    let text = session(
        "d util.urx:1,d,d main.urx:8,c,c,c,d 8,d main.urx:14,c,v,p y + extra + base,p suma,p caja.total + m.factorial(4),p nada,p 1 +,zz,d 99,c",
    );
    assert_eq!(text.matches("main.urx:8\n*    8 |").count(), 3, "{text}");
    assert_eq!(text.matches("main.urx:14\n*   14 |").count(), 1, "{text}");
    for expected in [
        "Se detendrá en util.urx:2",
        "    suma = 15\n",
        "    base = 100\n",
        "    lista = [2, 4, 6]\n",
        "depurar> 115\n",
        "depurar> 15\n",
        "depurar> 25\n",
        "Variable no definida 'nada'",
        "Expresión inesperada",
        "No existe la orden 'zz'",
        "no hay nada que ejecutar",
    ] {
        assert!(text.contains(expected), "{expected}\n{text}");
    }
}

/// An editor that debugs a program with `umbrix dap`.
struct Editor {
    child: std::process::Child,
    input: BufReader<std::process::ChildStdout>,
    sent: usize,
    /// What arrived while waiting for something else.
    seen: Vec<String>,
}

impl Editor {
    fn start(sb: &Sandbox) -> Self {
        let mut child = sb
            .command(env!("CARGO_BIN_EXE_umbrix"))
            .arg("dap")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, sent: 0, seen: Vec::new() }
    }

    fn receive(&mut self) -> Option<String> {
        let mut head = String::new();
        self.input.read_line(&mut head).unwrap();
        let length = head.trim().strip_prefix("Content-Length: ")?.parse().unwrap();
        self.input.read_line(&mut String::new()).unwrap();
        let mut body = vec![0; length];
        self.input.read_exact(&mut body).unwrap();
        Some(String::from_utf8(body).unwrap())
    }

    fn write(&mut self, body: &str) {
        let input = self.child.stdin.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        input.flush().unwrap();
    }

    fn ask(&mut self, command: &str, arguments: &str) -> usize {
        self.sent += 1;
        let seq = self.sent;
        self.write(&format!(
            r#"{{"seq":{seq},"type":"request","command":"{command}","arguments":{arguments}}}"#
        ));
        seq
    }

    /// The first message with all of this, among the ones not looked at yet.
    fn wait(&mut self, pieces: &[&str]) -> String {
        let fits = |m: &String| pieces.iter().all(|p| m.contains(p));
        if let Some(i) = self.seen.iter().position(fits) {
            return self.seen.remove(i);
        }
        loop {
            let message = self.receive().unwrap_or_else(|| panic!("{pieces:?}\n{:#?}", self.seen));
            if fits(&message) {
                return message;
            }
            self.seen.push(message);
        }
    }

    fn request(&mut self, command: &str, arguments: &str) -> String {
        let seq = self.ask(command, arguments);
        self.wait(&[&format!("\"request_seq\":{seq},")])
    }

    /// The program ended and so does the adapter.
    fn finish(mut self) {
        self.wait(&["\"event\":\"terminated\""]);
        assert!(self.child.wait().unwrap().success());
    }
}

/// A path as it goes inside a JSON message.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_str().unwrap().replace('\\', "\\\\"))
}

#[test]
fn editors_debug_programs_with_their_protocol() {
    let sb = Sandbox::new();
    sb.write("util.urx", "accion doble(n: int) -> int {\n    fijo r = n * 2\n    dar r\n}\n");
    sb.write(
        "main.urx",
        "usar \"util\"\nestructura Caja { alto: int }\nfijo caja = Caja { alto: 7 }\ndato suma = 0\nbucle i en 1..=5 {\n    suma += doble(i)\n}\ndecir \"suma {suma}\"\ndecir os.args()\n",
    );
    // The editor may know the folder by another name, and has to hear that one.
    let folder = sb.path("enlace");
    #[cfg(unix)]
    std::os::unix::fs::symlink(sb.path("."), &folder).unwrap();
    let folder = if folder.exists() { folder } else { sb.path("") };
    let main = quoted(&folder.join("main.urx"));
    let util = quoted(&folder.join("util.urx"));
    let mut editor = Editor::start(&sb);
    assert!(editor.request("initialize", "{}").contains("\"supportsLogPoints\":true"));
    assert!(editor.request("threads", "{}").contains("\"success\":false"));
    let launch = editor.ask("launch", &format!(r#"{{"program":{main},"args":["x y"]}}"#));
    editor.wait(&["\"event\":\"initialized\""]);
    let placed = editor.request(
        "setBreakpoints",
        &format!(
            r#"{{"source":{{"path":{main}}},"breakpoints":[{{"line":6,"condition":"i == 3"}},{{"line":7,"logMessage":"van \"{{suma}}\""}},{{"line":99}}]}}"#
        ),
    );
    // Nothing happens at a closing brace: the next line does.
    assert!(placed.contains(r#"{"verified":true,"line":6}"#), "{placed}");
    assert!(placed.contains(r#"{"verified":true,"line":8}"#), "{placed}");
    assert!(placed.contains(r#""verified":false,"line":99"#), "{placed}");
    let other = r#"{"source":{"path":"/otro.urx"},"breakpoints":[{"line":1}]}"#;
    assert!(editor.request("setBreakpoints", other).contains("no usa el archivo"));
    editor.request("configurationDone", "{}");
    assert!(editor.wait(&[&format!("\"request_seq\":{launch},")]).contains("\"success\":true"));

    editor.wait(&["\"event\":\"stopped\"", "\"reason\":\"breakpoint\""]);
    let value = |editor: &mut Editor, code: &str| {
        editor.request("evaluate", &format!(r#"{{"expression":"{code}"}}"#))
    };
    assert!(value(&mut editor, "suma + i").contains("\"result\":\"9\""));
    assert!(value(&mut editor, "nada").contains("\"success\":false"));
    let scopes = editor.request("scopes", r#"{"frameId":0}"#);
    assert!(scopes.contains("De esta acción") && scopes.contains("Del programa"), "{scopes}");
    let shape = value(&mut editor, "caja");
    let number = shape.split_once("\"variablesReference\":").unwrap().1.split('}').next().unwrap();
    let inside = editor.request("variables", &format!(r#"{{"variablesReference":{number}}}"#));
    assert!(inside.contains("\"name\":\"alto\"") && inside.contains("\"value\":\"7\""), "{inside}");

    editor.request("stepIn", "{}");
    editor.wait(&["\"event\":\"stopped\"", "\"reason\":\"step\""]);
    let stack = editor.request("stackTrace", "{}");
    assert!(stack.contains("\"name\":\"doble\"") && stack.contains(&util), "{stack}");
    assert!(stack.contains("\"name\":\"(programa)\"") && stack.contains(&main), "{stack}");
    editor.request("stepOut", "{}");
    editor.wait(&["\"event\":\"stopped\""]);
    let stack = editor.request("stackTrace", "{}");
    assert!(stack.contains("\"line\":6") && !stack.contains("doble"), "{stack}");
    editor.request("continue", "{}");
    editor.wait(&["\"event\":\"output\"", "van \\\"30\\\""]);
    editor.wait(&["\"event\":\"output\"", "suma 30"]);
    editor.wait(&["\"event\":\"output\"", "[x y]"]);
    editor.wait(&["\"exitCode\":0"]);
    editor.finish();
}

#[test]
fn editors_can_end_a_program_or_run_it_in_their_terminal() {
    let sb = Sandbox::new();
    sb.write("lento.urx", "dato i = 0\nbucle mientras verdadero { i += 1 }\n");
    sb.write("malo.urx", "decir nada\n");
    let program = |name: &str| format!(r#"{{"program":{},"stopOnEntry":true}}"#, quoted(&sb.path(name)));

    let mut editor = Editor::start(&sb);
    editor.request("initialize", "{}");
    editor.ask("launch", &program("lento.urx"));
    editor.wait(&["\"event\":\"initialized\""]);
    editor.request("configurationDone", "{}");
    editor.wait(&["\"event\":\"stopped\"", "\"reason\":\"entry\""]);
    editor.request("continue", "{}");
    assert!(editor.request("stackTrace", "{}").contains("antes hay que pausarlo"));
    editor.request("pause", "{}");
    editor.wait(&["\"event\":\"stopped\"", "\"reason\":\"pause\""]);
    editor.request("continue", "{}");
    assert!(editor.request("disconnect", "{}").contains("\"success\":true"));
    editor.finish();

    let mut editor = Editor::start(&sb);
    editor.request("initialize", "{}");
    let answer = editor.request("launch", &program("no.urx"));
    assert!(answer.contains("No existe el archivo"), "{answer}");
    let answer = editor.request("launch", &program("malo.urx"));
    assert!(answer.contains("El programa tiene errores"), "{answer}");
    editor.wait(&["\"category\":\"stderr\"", "Identificador no definido"]);
    editor.finish();

    // With a terminal, the editor is the one that starts the program.
    sb.write("hola.urx", "decir input()\n");
    let mut editor = Editor::start(&sb);
    editor.request("initialize", r#"{"supportsRunInTerminalRequest":true}"#);
    editor.ask("launch", &format!(r#"{{"program":{}}}"#, quoted(&sb.path("hola.urx"))));
    let asked = editor.wait(&["\"command\":\"runInTerminal\""]);
    let link = asked.split_once("\"UMBRIX_DAP\":\"").unwrap().1.split('"').next().unwrap();
    // Someone who does not know the word is not listened to.
    let port = link.split_once(':').unwrap().0;
    let mut stranger = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    stranger.write_all(b"Content-Length: 3\r\n\r\n\"x\"").unwrap();
    let seq = asked.split_once("\"seq\":").unwrap().1.trim_end_matches('}').to_string();
    editor.write(&format!(r#"{{"seq":90,"type":"response","request_seq":{seq},"success":true}}"#));
    let mut child = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .args(["depurar", "hola.urx"])
        .env("UMBRIX_DAP", link)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"escrito\n").unwrap();
    editor.wait(&["\"event\":\"initialized\""]);
    editor.request("configurationDone", "{}");
    assert_eq!(ok(child.wait_with_output().unwrap()), "escrito\n");
    editor.finish();
}

// ---------- Console ----------

/// Types some lines in the console and returns what it printed, without the prompts.
fn console(sb: &Sandbox, typed: &str) -> (String, String) {
    let mut child = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(typed.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let shown = lines(&out.stdout)
        .replace("umbrix> ", "")
        .replace("   ...> ", "");
    let shown = shown.split_once("\n\n").unwrap().1.to_string();
    (shown, lines(&out.stderr))
}

#[test]
fn console_reads_blocks_and_remembers() {
    let sb = Sandbox::new();
    let (out, err) = console(
        &sb,
        "accion doble(n: int) -> int {\n    dar n * 2\n}\ndato total = doble(4)\n\
         si total > 1 {\n  total += 1\n  decir \"ahora {total}\"\n} sino {\n  decir \"no\"\n}\n\
         fijo t = \"\"\"\n  dos\n  líneas\n  \"\"\"\nt\n[1, 2] |>\n  map(\\x => doble(x))\n\
         usar \"std/math\" como m\nm.factorial(4)\n",
    );
    assert_eq!(err, "");
    assert_eq!(out, "ahora 9\n=> dos\nlíneas\n=> [2, 4]\n=> 24\n");
}

#[test]
fn a_mistake_in_the_console_does_not_lose_what_there_was() {
    let sb = Sandbox::new();
    let (out, err) = console(
        &sb,
        "dato x = 5\nfijo x = 1 / 0\nx + 1\ndecir (\n:cancelar\ndecir nada\nfijo x: text = 3\nx * 2\n\
         fijo a = 1; fijo b = 1 / 0\na\nb\naccion f(n) => 1 / n\ndecir 1\nf(0)\nx\n",
    );
    assert_eq!(out, "=> 6\n=> 10\n=> 1\n1\n=> 5\n", "{err}");
    assert_eq!(err.matches("División por cero").count(), 3, "{err}");
    assert!(
        err.contains("'nada'") && err.contains("No se puede asignar 'int' a 'x'"),
        "{err}"
    );
    assert!(err.contains("Identificador no definido 'b'"), "{err}");
    // The error of an action shows its own line, although others came after.
    assert!(err.contains("1 | accion f(n) => 1 / n\n"), "{err}");
}

#[test]
fn console_commands() {
    let sb = Sandbox::new();
    sb.write("mio.urx", "# Un módulo\nusar \"partes/otro\"\nfijo base = 10\naccion triple(n: int) -> int => n * tres()\n");
    sb.write("partes/otro.urx", "accion tres() => 3");
    let (out, err) = console(
        &sb,
        ":ayuda\n:cargar mio.urx\ntriple(base)\n:tipo triple\n:tipo [base]\n:tipo cortar\n:tipo x +\n:tipo math.sqrt\n\
         :borrar\nbase\n:cargar no.urx\n:nada\n:historial\n",
    );
    for expected in [
        ":repetir n",
        "=> 30\n",
        "accion triple(n: int) -> int\n",
        "[int]\n",
        "accion cortar(valor: any, desde: int, hasta: int = ...)\nParte de una lista",
        "accion math.sqrt(x: número) -> float\nRaíz cuadrada.",
        "Se olvidó todo lo definido.",
        "    1  triple(base)\n    2  base\n",
    ] {
        assert!(out.contains(expected), "{expected}\n{out}\n{err}");
    }
    assert!(err.contains("Identificador no definido 'base'"), "{err}");
    assert!(err.contains("No se pudo leer 'no.urx'") && err.contains("No existe ':nada'"));
    // The history goes on in another session, and an entry can be run again.
    let (out, _) = console(&sb, "fijo uno = 1\n:repetir 1\n:repetir 3\nuno +\n1\n:historial\n");
    assert!(out.contains("    3  fijo uno = 1\n"), "{out}");
    assert!(out.contains("=> 2\n") && out.ends_with("  uno +\n       1\n"), "{out}");
    assert!(sb.root.join("home/.umbrix/historial").exists());
}

// ---------- umbrix new ----------

#[test]
fn new_projects_work_from_the_start() {
    let sb = Sandbox::new();
    for (i, template) in ["consola", "web", "api", "juego"].iter().enumerate() {
        let name = format!("mi ñandú {i}");
        let args = ["new", &name, "--plantilla", template];
        let out = ok(sb.umbrix(if i == 0 { &args[..2] } else { &args }));
        assert!(out.contains("creado"), "{out}");
        let inside = |args: &[&str]| -> Output {
            let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
            cmd.current_dir(sb.path(&name)).args(args).output().unwrap()
        };
        let out = ok(inside(&["test"]));
        assert!(out.contains("1 correctos, 0 con fallas"), "{template}: {out}");
        ok(inside(&["lint", "src/main.urx"]));
        ok(inside(&["fmt", "--revisar"]));
        for file in ["README.md", "umbrix.toml", "src/main.urx"] {
            let text = sb.read(&format!("{name}/{file}"));
            assert!(!text.contains("{{nombre"), "{file}");
        }
        let readme = sb.read(&format!("{name}/README.md"));
        assert!(readme.starts_with(&format!("# {name}\n")));
    }
    let mut child = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .current_dir(sb.path("mi ñandú 3"))
        .args(["run", "src/main.urx"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let typed = "b\nc\nd\nf\ng\nh\nj\nk\nl\nm\nn\np\nq\nr\ns\nt\nv\n";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(typed.as_bytes())
        .unwrap();
    let out = ok(child.wait_with_output().unwrap());
    assert!(
        out.contains("Se acabaron las vidas") && out.ends_with("¡Hasta pronto!\n"),
        "{out}"
    );

    let e = err(sb.umbrix(&["new", "x", "--plantilla", "nada"]));
    assert!(e.contains("consola|web|api|juego"), "{e}");
    assert!(err(sb.umbrix(&["new", "a\"b"])).contains("no sirve como nombre"));
    assert!(err(sb.umbrix(&["new", "mi ñandú 0"])).contains("ya existe"));
}

// ---------- Packages ----------

/// Repositories of this computer in the place of GitHub.
struct Repositories {
    folder: PathBuf,
}

impl Repositories {
    fn new(sb: &Sandbox) -> Self {
        let folder = sb.root.join("github");
        fs::create_dir_all(&folder).unwrap();
        Self { folder }
    }

    fn git(&self, repo: &str, args: &[&str]) -> String {
        let folder = self.folder.join(repo);
        fs::create_dir_all(&folder).unwrap();
        let out = Command::new("git")
            .args(["-c", "user.name=ana", "-c", "user.email=ana@example.com"])
            .args(["-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
            .args(["-c", "tag.gpgsign=false"])
            .args(args)
            .current_dir(folder)
            .output()
            .unwrap();
        ok(out).trim().to_string()
    }

    /// Saves a file in a repository, creating it if needed, and returns the commit.
    fn publish(&self, repo: &str, file: &str, text: &str) -> String {
        if !self.folder.join(repo).join(".git").exists() {
            self.git(repo, &["init", "-q"]);
        }
        fs::write(self.folder.join(repo).join(file), text).unwrap();
        self.git(repo, &["add", "."]);
        self.git(repo, &["commit", "-q", "-m", "cambio"]);
        self.git(repo, &["rev-parse", "HEAD"])
    }
}

fn umbrix_with(sb: &Sandbox, repos: &Repositories, args: &[&str]) -> Output {
    sb.command(env!("CARGO_BIN_EXE_umbrix"))
        .env("UMBRIX_PAQUETES_DE_PRUEBA", &repos.folder)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn the_lock_gives_everybody_the_same_packages() {
    if !has("git") {
        return;
    }
    let sb = Sandbox::new();
    let repos = Repositories::new(&sb);
    let first = repos.publish("ana/util", "lib.urx", "accion version() => \"uno\"");
    let run = |args: &[&str]| umbrix_with(&sb, &repos, args);

    let out = ok(run(&["add", "github:ana/util"]));
    assert!(out.contains("usar \"util\"") && out.contains(&first[..7]), "{out}");
    assert!(sb.read("umbrix.toml").contains("util = \"github:ana/util\""));
    let lock = sb.read("umbrix.lock");
    assert!(lock.contains(&format!("commit = \"{first}\"")), "{lock}");
    sb.write("main.urx", "usar \"util\"\ndecir version()");
    assert_eq!(ok(run(&["run", "main.urx"])), "uno\n");

    // The author publishes something else: who clones the project still gets the same.
    let second = repos.publish("ana/util", "lib.urx", "accion version() => \"dos\"");
    fs::remove_dir_all(sb.path(".umbrix_modules")).unwrap();
    assert!(ok(run(&["install"])).contains("Paquetes instalados: 1"));
    assert_eq!(ok(run(&["run", "main.urx"])), "uno\n");
    assert!(ok(run(&["install"])).contains("Paquetes instalados: 0"));
    assert_eq!(sb.read("umbrix.lock"), lock);

    // Until they ask for the new one.
    let out = ok(run(&["actualizar"]));
    let change = format!("util: {} -> {}", &first[..7], &second[..7]);
    assert!(out.contains(&change), "{out}");
    assert_eq!(ok(run(&["run", "main.urx"])), "dos\n");
    assert!(ok(run(&["update-packages", "util"])).contains("al día"));
    assert!(err(run(&["actualizar", "otro"])).contains("ningún paquete llamado 'otro'"));

    // Someone else's lock moves the installed package to its commit.
    sb.write("umbrix.lock", &lock);
    assert!(ok(run(&["install"])).contains("Paquetes instalados: 1"));
    assert_eq!(ok(run(&["run", "main.urx"])), "uno\n");
    sb.write("umbrix.lock", &lock.replace(&first[..8], "zzzzzzzz"));
    assert!(err(run(&["install"])).contains("umbrix.lock está dañado"));
    // Nothing of the preparation stays in the folder.
    let inside: Vec<String> = fs::read_dir(sb.path(".umbrix_modules"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(inside, ["util"]);
}

#[test]
fn packages_can_ask_for_a_version_and_for_other_packages() {
    if !has("git") {
        return;
    }
    let sb = Sandbox::new();
    let repos = Repositories::new(&sb);
    repos.publish("ana/base", "lib.urx", "accion base() => \"b1\"");
    repos.git("ana/base", &["tag", "-a", "v1.0", "-m", "uno"]);
    let newer = repos.publish("ana/base", "lib.urx", "accion base() => \"b2\"");
    repos.publish("leo/util", "lib.urx", "usar \"base\"\naccion util() => \"util con {base()}\"");
    let needs = "[project]\nname = \"util\"\n[dependencies]\nbase = \"github:ana/base@v1.0\"\n";
    repos.publish("leo/util", "umbrix.toml", needs);
    let run = |args: &[&str]| umbrix_with(&sb, &repos, args);

    ok(run(&["add", "github:leo/util"]));
    sb.write("main.urx", "usar \"util\"\ndecir util()");
    assert_eq!(ok(run(&["run", "main.urx"])), "util con b1\n");
    let lock = sb.read("umbrix.lock");
    assert!(lock.contains("origen = \"github:ana/base@v1.0\""), "{lock}");

    // What the project asks for wins over what a package asks for.
    ok(run(&["add", &format!("github:ana/base@{newer}")]));
    assert_eq!(ok(run(&["run", "main.urx"])), "util con b2\n");

    // Two origins for one name need someone to choose.
    repos.publish("leo/otro", "lib.urx", "accion otro() => 1");
    repos.publish("leo/otro", "umbrix.toml", "[dependencies]\nbase = \"github:eva/base\"\n");
    repos.publish("leo/util", "umbrix.toml", "[dependencies]\nbase = \"github:eva/base\"\n");
    let toml = sb.read("umbrix.toml");
    let installed = || {
        let folder = fs::read_dir(sb.path(".umbrix_modules")).unwrap();
        let mut names: Vec<_> = folder.map(|e| e.unwrap().file_name()).collect();
        names.sort();
        names
    };
    // One that was not there and one that was.
    for package in ["github:leo/otro", "github:leo/util"] {
        let e = err(run(&["add", package]));
        assert!(e.contains("'base' se pide de dos formas"), "{e}");
        assert_eq!(sb.read("umbrix.toml"), toml, "un fallo no cambia el proyecto");
        assert_eq!(installed(), ["base", "util"]);
        assert!(!sb.read(".umbrix_modules/util/umbrix.toml").contains("eva"));
    }

    let e = err(run(&["add", "github:ana/base@v9"]));
    assert!(e.contains("no tiene la versión 'v9'. Tiene: v1.0"), "{e}");
    let e = err(run(&["add", "github:leo/util@v1"]));
    assert!(e.contains("No publica versiones"), "{e}");
    assert_eq!(ok(run(&["run", "main.urx"])), "util con b2\n");
    assert!(err(run(&["add", "github:nadie/nada"])).contains("no existe o es privado"));
    // Only a folder of this computer can stand for GitHub.
    let out = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .env("UMBRIX_PAQUETES_DE_PRUEBA", "https://malo.example")
        .args(["add", "github:ana/base"])
        .output()
        .unwrap();
    assert!(err(out).contains("debe ser una carpeta de este equipo"));
}

#[cfg(unix)]
#[test]
fn packages_cannot_bring_links_to_other_places() {
    if !has("git") {
        return;
    }
    let sb = Sandbox::new();
    let repos = Repositories::new(&sb);
    let secret = sb.root.join("secreto.urx");
    fs::write(&secret, "decir \"secreto\"").unwrap();
    fs::create_dir_all(repos.folder.join("eva/malo")).unwrap();
    std::os::unix::fs::symlink(&secret, repos.folder.join("eva/malo/lib.urx")).unwrap();
    repos.publish("eva/malo", "x.txt", "x");
    ok(umbrix_with(&sb, &repos, &["add", "github:eva/malo"]));
    let installed = sb.path(".umbrix_modules/malo/lib.urx");
    assert!(!fs::symlink_metadata(&installed).unwrap().is_symlink());
    sb.write("main.urx", "usar \"malo\"");
    let out = umbrix_with(&sb, &repos, &["run", "main.urx"]);
    assert!(!lines(&out.stdout).contains("secreto"));
}
