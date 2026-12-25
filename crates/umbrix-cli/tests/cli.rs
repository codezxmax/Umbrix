//! End-to-end tests: they run the real `umbrix` binary the way a user would.

use std::fs;
use umbrix_eval::stdlib::parse_json;
use umbrix_eval::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

mod sandbox;
use sandbox::*;

// ---------- The interpreter and the web agree ----------

fn web_output(sb: &Sandbox, program: &str) -> String {
    let page = sb.path("page.html");
    ok(sb.umbrix(&["build", "--web", program, "-o", page.to_str().unwrap()]));
    // The page only needs these two DOM functions to print.
    let harness = sb.write(
        "harness.js",
        r#"const html = require("fs").readFileSync(process.argv[2], "utf8");
const code = html.split("<script>\n")[1].split("\n</script>")[0];
let text = "";
const out = { append(x) { text += typeof x === "string" ? x : x.textContent; } };
globalThis.document = { getElementById: () => out, createElement: () => ({}) };
(0, eval)(code);
process.on("exit", () => process.stdout.write(text));
"#,
    );
    ok(sb.command("node").arg(harness).arg(page).output().unwrap())
}

#[test]
fn interpreter_and_web_agree_on_the_whole_language() {
    let mut files = Vec::new();
    programs(&repo().join("tests/programas"), &mut files);
    assert!(files.len() >= 3);
    for program in files {
        let sb = Sandbox::new();
        let program = program.to_str().unwrap();
        let expected = ok(sb.umbrix(&["run", program]));
        assert!(expected.lines().count() > 20);
        if has("node") {
            assert_eq!(web_output(&sb, program), expected, "{program}");
        }
    }
}

// ---------- Programs for Node ----------

/// Builds `program` for Node and runs it with `args` and `input`.
fn node_run(sb: &Sandbox, program: &str, args: &[&str], input: &str) -> Output {
    let js = sb.path("programa.js");
    ok(sb.umbrix(&["build", "--node", program, "-o", js.to_str().unwrap()]));
    with_input(sb.command("node").arg(js).args(args), input)
}

fn with_input(cmd: &mut Command, input: &str) -> Output {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    child.wait_with_output().unwrap()
}

#[test]
fn programs_for_node_reach_the_system() {
    if !has("node") {
        return;
    }
    let sb = Sandbox::new();
    let program = r#"
decir os.args()
fijo nombre = input("¿Nombre? ")
decir "Hola {nombre} / {input()} / [{input()}]"
fs.mkdir("d/e")
fs.write("d/x.txt", "ñ1\n")
fs.append("d/x.txt", "2")
decir [fs.read("d/x.txt"), fs.exists("d/nada"), fs.walk("d"), fs.stat("d/x.txt"), fs.stat("d/nada").exists]
decir map(fs.list("d"), \x => [x.name, x.path, x.is_dir])
fs.replace("d/x.txt", "ñ3")
fs.replace("d/nuevo.txt", "n")
decir [fs.read("d/x.txt"), fs.read("d/nuevo.txt"), len(fs.list("d")), starts_with(intentar(\() => fs.replace("nada/x", "")).error, "fs.replace('nada/x') falló: ")]
decir fs.copy("d/x.txt", "d/y.txt")
fs.rename("d/y.txt", "d/z.txt")
fs.write_bytes("d/b.bin", [255, 0, 300, 65])
decir fs.read_bytes("d/b.bin")
decir intentar(\() => fs.read("d/b.bin")).error
decir starts_with(intentar(\() => fs.read("nada")).error, "fs.read('nada') falló: ")
decir intentar(\() => fs.remove_dir("d")).ok
fs.remove("d/z.txt")
fs.remove_dir("d", verdadero)
decir [fs.exists("d"), os.name(), os.env("NO_EXISTE") ?? "sin variable"]
decir intentar(\() => os.run("no_existe_este_programa")).ok
decir [crypto.sha256("abc"), len(umbrix.recurso("std/math.urx")) > 10, umbrix.recurso("nada") ?? "no hay"]
decir ordenar(umbrix.nativas())
fijo t = time.now()
time.sleep(60)
decir time.now() - t >= 59
accion f(n: int) -> int { si n == 0 => dar 0
    dar 1 + f(n - 1) }
decir f(20000)
accion g(n: int) -> int => g(n + 1) + 1
decir g(0) ?? "recursión detenida"
decir [1e999, formatear(5, "1001") ?? "demasiado ancho", formatear(5, ".2x") ?? "sin decimales"]
os.exit(7)
"#;
    sb.write("main.urx", program);
    let input = "Ana\r\nseg\nfin";
    let expected = with_input(
        sb.command(env!("CARGO_BIN_EXE_umbrix"))
            .args(["run", "main.urx", "uno", "dos tres"]),
        input,
    );
    assert_eq!(expected.status.code(), Some(7), "{}", lines(&expected.stderr));
    let actual = node_run(&sb, "main.urx", &["uno", "dos tres"], input);
    assert_eq!(lines(&actual.stdout), lines(&expected.stdout), "{}", lines(&actual.stderr));
    assert_eq!(actual.status.code(), Some(7));

    // Errors go to their own output and end with a code.
    sb.write("main.urx", "decir 1\nfallar(\"roto\")");
    let out = node_run(&sb, "main.urx", &[], "");
    assert_eq!(lines(&out.stdout), "1\n");
    assert_eq!(err(out), "Error de ejecución: roto\n");
    sb.write("main.urx", "decir intentar(\\() => sqlite.query(\"a\", \"b\")).error");
    let out = sb.umbrix(&["build", "--node", "main.urx"]);
    assert!(lines(&out.stderr).contains("no existen en Node"));
    let out = sb.command("node").arg(sb.path("main.js")).output().unwrap();
    assert_eq!(ok(out), "sqlite.query() no está disponible en Node\n");
}

#[test]
fn a_disk_or_home_folder_is_never_removed_in_node() {
    if !has("node") {
        return;
    }
    // Only the decision is tested: nothing is removed.
    let runtime = fs::read_to_string(repo().join("crates/umbrix-web/src/node.js")).unwrap();
    let start = runtime.find("function __isVital(").unwrap();
    let end = runtime.find("function __removeDir(").unwrap();
    let sb = Sandbox::new();
    let js = sb.write(
        "vital.js",
        &format!(
            "{}\nconst path = require(\"path\").posix;\n\
             const t = (dir) => __isVital(dir, \"/home/ana\", \"/work/app\");\n\
             console.log([\"/\", \"/home\", \"/home/ana\", \"/work\", \"/work/app\"].every(t),\n\
             [\"/work/app/dist\", \"/home/ana/tmp\", \"/home/an\", \"/tmp/x\"].some(t));",
            runtime[start..end].replace("require(\"path\")", "require(\"path\").posix")
        ),
    );
    let out = sb.command("node").arg(js).output().unwrap();
    assert_eq!(ok(out), "true false\n");
}

// ---------- The compiler written in Umbrix ----------

fn compiler() -> String {
    repo().join("compiler/main.urx").to_str().unwrap().to_string()
}

#[test]
fn the_compiler_written_in_umbrix_compiles_itself() {
    if !has("node") {
        return;
    }
    let sb = Sandbox::new();
    let compiler = compiler();
    // First the interpreter runs it, and then its own output, in Node.
    ok(sb.umbrix(&["run", &compiler, &compiler, "-o", "uno.js"]));
    for (program, output) in [("uno.js", "dos.js"), ("dos.js", "tres.js")] {
        let mut cmd = sb.command("node");
        ok(cmd.args([program, &compiler, "-o", output]).output().unwrap());
    }
    ok(sb.umbrix(&["build", "--node", &compiler, "-o", "rust.js"]));
    let first = sb.read("uno.js");
    assert!(first == sb.read("dos.js"), "la segunda etapa da otro resultado");
    assert!(first == sb.read("tres.js"), "la tercera etapa da otro resultado");
    assert!(first == sb.read("rust.js"), "el compilador en Rust da otro resultado");
}

#[test]
fn the_compiler_written_in_umbrix_understands_the_whole_language() {
    let sb = Sandbox::new();
    let compiler = compiler();
    let mut files = Vec::new();
    programs(&repo().join("tests/programas"), &mut files);
    for program in &files {
        let program = program.to_str().unwrap();
        ok(sb.umbrix(&["run", &compiler, program, "-o", "suyo.js"]));
        ok(sb.umbrix(&["build", "--node", program, "-o", "rust.js"]));
        assert!(sb.read("suyo.js") == sb.read("rust.js"), "{program}");
        if has("node") {
            let expected = ok(sb.umbrix(&["run", program]));
            let out = sb.command("node").arg("suyo.js").output().unwrap();
            assert_eq!(ok(out), expected, "{program}");
        }
    }
    // Imports, with the names of each file.
    sb.write("a.urx", "accion leer(x: int = 2) => x\naccion _oculta() => \"a\"\naccion ver() => _oculta()\nestructura Caja { v: int }");
    sb.write("b/b.urx", "usar \"c\"\naccion leer() => \"b{cosa()}\"\naccion _oculta() => 1\naccion sin_uso() => 2");
    sb.write("b/c.urx", "accion cosa() => \"c\"");
    sb.write(".umbrix_modules/pk/lib.urx", "accion del_paquete() => \"pk\"");
    sb.write("main.urx", "usar \"std/math\"\nusar \"a\" como a\nusar \"b/b\"\nusar \"pk\"\n\
        accion len(x) => 9\ndecir [a.leer(), leer(), a.ver(), len(1), factorial(4), del_paquete(), a.Caja { v: 1 }]");
    let expected = "[2, bc, a, 9, 24, pk, Caja { v: 1 }]\n";
    assert_eq!(ok(sb.umbrix(&["run", "main.urx"])), expected);
    ok(sb.umbrix(&["run", &compiler, "main.urx"]));
    ok(sb.umbrix(&["build", "--node", "main.urx", "-o", "rust.js"]));
    assert!(sb.read("main.js") == sb.read("rust.js"));
}

#[test]
fn the_compiler_written_in_umbrix_explains_errors_the_same_way() {
    let sb = Sandbox::new();
    sb.write("uno.urx", "accion leer() => 1\naccion Escribir() => 2");
    sb.write("dos.urx", "accion leer() => 2");
    let compiler = compiler();
    for code in [
        "fijo = 1\ndecir (1\nfijo x = 12ab",
        "decir \"año {1 +} fin\"",
        "decir \"\"\"\n    ñu {1}\n    {si}\n    \"\"\"",
        "decir \"{upper(\"x {1 2}\")}\"",
        "decir \"{x:zz}\" + 'a'",
        "### sin cerrar",
        "fijo x = si verdadero { 1 }",
        "segun 1 { [a, 1] | [1, b] => 1 }",
        "f(a: 1, 2)\nf(1) += 2\n1 = 2",
        "accion f(a: int = 1, b) => a\nestructura P { x: [int }\nopciones E { A, A }",
        "usar \"no_existe\"\nusar \"std/tampoco\"",
        "usar \"uno\"\nusar \"dos\"\nleer()",
        "usar \"uno\" como u\nu.lear()\nu.nada_que_ver()\nfijo x: u.Tabla = u",
        "fijo x = 9223372036854775808",
        "si verdadero {\n fijo x = )\n bucle 2 { decir 1 + }\n decir 2 }\ndecir \"Total:\" 3\nfijo y = 5 5; decir y",
        "segun 2 { (1..=2) + 1 => 1 }",
        "fijo m: map<int, text> = {}\nfijo n: map<text> = {}",
        "usar \"uno\" como u\nfijo u = 1",
        "usar \"uno\" como u\nu.leer = 2",
        &format!("fijo x = {}1", "(".repeat(500)),
    ] {
        sb.write("main.urx", code);
        let expected = err(sb.umbrix(&["build", "--node", "main.urx"]));
        let out = sb.umbrix(&["run", &compiler, "main.urx"]);
        assert_eq!(out.status.code(), Some(1), "{code}");
        assert_eq!(lines(&out.stdout), expected, "{code}");
    }
}

#[test]
fn the_steps_of_the_compiler_pass_their_own_tests() {
    let sb = Sandbox::new();
    let tests = repo().join("tests/compilador_test.urx");
    let out = ok(sb.umbrix(&["run", tests.to_str().unwrap()]));
    assert!(out.contains("TODOS LOS TESTS PASARON"), "{out}");
}

// ---------- Web pages ----------

#[test]
fn web_page_survives_hostile_text() {
    let sb = Sandbox::new();
    sb.write(
        "x.urx",
        "decir \"</script><script>alert(1)</script> <!-- @@SCRIPT@@ @@TITLE@@\"",
    );
    ok(sb.umbrix(&["build", "--web", "x.urx"]));
    let html = sb.read("x.html");
    assert_eq!(html.matches("</script>").count(), 1);
    assert!(!html.contains("alert(1)</script>"));
}

#[test]
fn web_build_warns_about_functions_missing_in_browsers() {
    let sb = Sandbox::new();
    sb.write("x.urx", "decir fs.read(\"a.txt\") or \"sin archivo\"");
    let out = sb.umbrix(&["build", "--web", "x.urx"]);
    assert!(lines(&out.stderr).contains("fs.read"));
    assert!(out.status.success());
}

// ---------- Library and examples ----------

#[test]
fn every_std_module_loads_on_its_own() {
    let sb = Sandbox::new();
    let mut count = 0;
    for entry in fs::read_dir(repo().join("std")).unwrap() {
        let name = entry.unwrap().path();
        let name = name.file_stem().unwrap().to_str().unwrap().to_string();
        assert_eq!(
            sb.run(&format!("usar \"std/{name}\"\ndecir \"listo\"")),
            "listo\n",
            "std/{name}"
        );
        let file = repo().join("std").join(format!("{name}.urx"));
        ok(sb.umbrix(&["check", file.to_str().unwrap()]));
        count += 1;
    }
    assert!(count >= 47);
}

/// Runs the test programs of the library as `umbrix test` does, and the ones that do not
/// need the system also in the browser runtime, which must print the same.
#[test]
fn the_library_passes_its_own_tests() {
    let sb = Sandbox::new();
    fs::create_dir_all(sb.path("tests")).unwrap();
    fs::create_dir_all(sb.path("examples")).unwrap();
    sb.write("examples/bienvenida.urx", "decir 1");
    let mut files = Vec::new();
    programs(&repo().join("tests"), &mut files);
    files.retain(|f| f.to_string_lossy().ends_with("_test.urx"));
    assert!(files.len() >= 5);
    for file in files {
        let program = file.to_str().unwrap();
        let expected = ok(sb.umbrix(&["run", program]));
        assert!(expected.contains("TODOS LOS TESTS PASARON"), "{program}\n{expected}");
        let pure = ["numeros", "listas"].iter().any(|n| program.contains(n));
        if pure && has("node") {
            assert_eq!(web_output(&sb, program), expected, "{program}");
        }
    }
}

/// Every `.urx` under a folder of the repository.
fn programs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            programs(&path, out);
        } else if path.extension().is_some_and(|e| e == "urx") {
            out.push(path);
        }
    }
}

#[test]
fn every_example_and_documented_program_passes_check() {
    let sb = Sandbox::new();
    let mut files = Vec::new();
    for dir in ["examples", "compiler", "tests", "site/ejemplos"] {
        programs(&repo().join(dir), &mut files);
    }
    for path in files {
        let out = sb.umbrix(&["check", path.to_str().unwrap()]);
        // The one that teaches how to read an error message.
        assert_eq!(out.status.success(), !path.ends_with("ayuda.urx"), "{path:?}");
        // The formatter must accept it and must not change what it means.
        let copy = sb.write("copia.urx", &fs::read_to_string(&path).unwrap());
        let tree = |file: &Path| {
            lines(&sb.umbrix(&["ast", file.to_str().unwrap()]).stdout)
                .lines()
                .filter(|l| !["start:", "end:", "line:", "col:"].iter().any(|k| l.contains(k)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let before = tree(&copy);
        ok(sb.umbrix(&["fmt", copy.to_str().unwrap()]));
        assert!(tree(&copy) == before, "fmt cambia {path:?}");
    }
    for doc in [
        "README.md",
        "docs/MANUAL_COMPLETO.md",
        "docs/APRENDER_UMBRIX.md",
        "docs/UMBRIX_SPEC.md",
    ] {
        let text = lines(&fs::read(repo().join(doc)).unwrap());
        let blocks: Vec<&str> = text
            .split("```umbrix\n")
            .skip(1)
            .map(|b| b.split("```").next().unwrap())
            .collect();
        assert!(!blocks.is_empty());
        for block in blocks {
            sb.write("doc.urx", block);
            let out = sb.umbrix(&["check", "doc.urx"]);
            assert!(
                out.status.success(),
                "{doc}:\n{block}\n{}",
                lines(&out.stderr)
            );
        }
    }
}

#[test]
fn every_lesson_of_the_course_can_be_solved() {
    let sb = Sandbox::new();
    let text = fs::read_to_string(repo().join("site/curso.json")).unwrap();
    let Ok(Value::List(lessons)) = parse_json(&text, Default::default()) else {
        panic!("curso.json no es una lista");
    };
    assert!(lessons.borrow().len() >= 14);
    for lesson in lessons.borrow().iter() {
        let Value::Map(lesson) = lesson else {
            panic!("una lección no es un mapa");
        };
        let part = |name: &str| lesson.borrow().get(name).expect(name).to_string();
        let expected = part("espera") + "\n";
        assert_eq!(sb.run(&part("solucion")), expected, "{}", part("titulo"));
        sb.write("main.urx", &part("inicio"));
        let first = sb.umbrix(&["run", "main.urx"]);
        assert_ne!(lines(&first.stdout), expected, "ya resuelta: {}", part("titulo"));
        for name in ["titulo", "texto", "pista"] {
            assert!(!part(name).is_empty());
        }
    }
}

#[test]
fn failing_test_suite_ends_with_error_code() {
    let sb = Sandbox::new();
    let suite = |expected: i32| {
        format!("usar \"std/test\"\ntest_igual(\"suma\", 1 + 1, {expected})\ntest_resumen()")
    };
    assert!(sb.run(&suite(2)).contains("1/1 pasaron"));
    sb.write("main.urx", &suite(3));
    let out = sb.umbrix(&["run", "main.urx"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(lines(&out.stdout).contains("0/1 pasaron"));
}

// ---------- Interpreter ----------

#[test]
fn spawn_sees_a_copy_of_the_variables_around_it() {
    let sb = Sandbox::new();
    let out = sb.run(
        r#"
estructura Caja {
    v: int,
    accion doble() -> int => self.v * 2
}
accion lanzar(url: text, caja) {
    dato lista = [1]
    paralelo {
        push(lista, 2)
        caja.v = 50
        decir "{url} {lista} {caja.doble()} {ayuda(1)}"
    }
    time.sleep(300)
    decir "{lista} {caja.v}"
}
accion ayuda(n: int) -> int => n + 1
lanzar("http://x", Caja { v: 4 })
"#,
    );
    assert_eq!(out, "http://x [1, 2] 100 2\n[1] 4\n");
}

#[test]
fn runaway_programs_report_an_error_instead_of_crashing() {
    let sb = Sandbox::new();
    let e = sb.run_err("accion f(n: int) -> int => f(n + 1)\ndecir f(0)");
    assert!(e.contains("Recursión demasiado profunda"), "{e}");
    // Deep but finite recursion still works.
    let out = sb.run("accion f(n: int) -> int {\n si n == 0 => dar 0\n dar 1 + f(n - 1)\n}\ndecir f(5000)");
    assert_eq!(out, "5000\n");
    // Numbers that do not fit are never replaced by wrong ones.
    let out = sb.run("fijo m = 0 - 9223372036854775807 - 1\ndecir \"{m % -1}\"");
    assert_eq!(out, "0\n");
    for operation in ["m / -1", "-m", "m - 1", "m * 2", "int(1e300)", "sum([m, -1])"] {
        let e = sb.run_err(&format!(
            "fijo m = 0 - 9223372036854775807 - 1\ndecir {operation}"
        ));
        assert!(e.contains("no cabe en un 'int'"), "{operation}: {e}");
    }
    let deep = format!("decir json.parse(\"{}\") ?? \"no\"", "[".repeat(100_000));
    assert_eq!(sb.run(&deep), "no\n");
    let nested = format!("decir {}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(sb.run_err(&nested).contains("demasiado anidado"));
    let e = sb.run_err("decir len(0..9000000000000000000)");
    assert!(e.contains("demasiado grande"), "{e}");
}

#[cfg(target_os = "linux")]
#[test]
fn recursive_local_actions_are_freed() {
    let sb = Sandbox::new();
    let out = sb.run(
        r#"
accion trabajo(n: int) -> int {
    fijo peso = join(map(0..500, \_i => "relleno{n}"), "")
    accion rec(k: int) -> int => si k == 0 { len(peso) } sino { rec(k - 1) }
    dar rec(2)
}
accion memoria() -> int {
    bucle linea en split(fs.read("/proc/self/status"), "\n") {
        si starts_with(linea, "VmRSS:") { dar int(trim(replace(cortar(linea, 6), "kB", ""))) }
    }
    dar 0
}
trabajo(0)
fijo antes = memoria()
bucle i en 0..20000 { trabajo(i) }
decir memoria() - antes < 20000
"#,
    );
    assert_eq!(out, "true\n");
}

/// Programs that would fail when they run, and what the checker says about each one.
#[test]
fn the_checker_follows_what_each_path_knows() {
    let sb = Sandbox::new();
    for (code, message) in [
        // Values that may be missing by the time they are used.
        ("dato x: int? = 5\nsi x != nulo { bucle 2 { decir x + 1\nx = nulo } }", "puede ser 'nulo'"),
        ("dato x: int? = 5\nsi x != nulo { accion f() -> int => x + 1\nx = nulo\ndecir f() }", "puede ser 'nulo'"),
        ("dato x: int? = 5\nfijo borrar = \\ { x = nulo }\nsi x != nulo { borrar()\ndecir x + 1 }", "Pudo cambiar"),
        ("estructura P { n: int? = nulo\naccion quitar(self) { self.n = nulo }\naccion f(self) -> int { si self.n != nulo { self.quitar()\ndar self.n }\ndar 0 } }", "Pudo cambiar"),
        // Cases without an answer.
        ("accion f(b: bool?) -> int => segun b { verdadero => 1, falso => 2 }", "faltan casos: 'nulo'"),
        ("opciones C { R, A }\nopciones F { P(c: C), Q }\naccion f(x: F) -> int => segun x { F.P(C.R) => 1, F.Q => 2 }", "'P(A)'"),
        ("accion f(xs: [int]) -> int => segun xs { [] => 0, [x] => x }", "'[_, _, ...]'"),
        ("segun \"a\" { 1..5 => decir 1, _ => decir 2 }", "Este caso nunca ocurre"),
        // Numbers of the other kind.
        ("fijo n: int = si falso { 1 } sino { 2.5 }", "'float'"),
        ("fijo xs: [int] = [1, 2.5]", "Cada elemento debe ser 'int', no 'float'"),
        ("accion f<T>(a: T, b: T) => 1\nf(1, \"a\")", "se esperaba 'int'"),
        // What maps, shapes and options hold.
        ("fijo m: map<text, int> = { a: 1, b: \"x\" }", "El valor de 'b' debe ser 'int', no 'text'"),
        ("dato m: map<text, int> = {}\nm.a = \"x\"", "a un mapa de 'int'"),
        ("dato m: map<text, int> = {}\nm[\"a\"] = 2.5", "a un mapa de 'int'"),
        ("fijo m: map<text, int> = { a: 1 }\ndecir upper(m.a)", "se esperaba 'text', se obtuvo 'int'"),
        ("fijo m: map<int, int> = {}", "Las claves de un mapa siempre son 'text'"),
        ("estructura Caja<T> { valor: T }\nfijo c = Caja { valor: 1 }\ndecir upper(c.valor)", "se obtuvo 'int'"),
        ("estructura Caja<T> { valor: T }\nfijo c: Caja<text> = Caja { valor: 1 }", "espera 'text', se obtuvo 'int'"),
        ("estructura Caja<T> { valor: T }\nfijo c: Caja<int, int> = Caja { valor: 1 }", "lleva 1 tipo(s)"),
        ("estructura P { x: int }\nfijo p: P<int> = P { x: 1 }", "no lleva tipos"),
        ("opciones R<T> { Bien(v: T), Mal }\naccion f(r: R<int>) -> text => segun r { R.Bien(v) => upper(v), R.Mal => \"\" }", "se obtuvo 'int'"),
        ("opciones R<T> { Bien(v: T), Mal }\naccion f() -> R<int> => R.Bien(\"x\")", "'R<text>'"),
        // Shapes.
        ("estructura P { x: int\naccion m(self) { self = nulo } }", "'self' no se puede reemplazar"),
        ("estructura P { x: int\naccion m(self) => 1\naccion m(self) => 2 }", "'m' está repetido en 'P'"),
        ("accion f() { fijo k = 1\nestructura P { x: int\naccion m(self) => self.x + k }\ndar P { x: 1 }.m() }\nf()", "'k' no se ve desde dentro"),
        ("accion f() { estructura P { x: int } }\nf()\ndecir P { x: 1 }", "Estructura no definida 'P'"),
        ("contrato K { accion e(self, x: int) -> int }\nestructura A: K { accion e(self, y: int) -> int => y }\naccion f(k: K) => k.e(x: 1)", "'A.e' llama 'y'"),
        // Half a line that would be forgotten.
        ("fijo total = 3\ndecir \"Total:\" total", "Sobra 'total'"),
        ("fijo x = 5 5", "Sobra '5'"),
    ] {
        sb.write("main.urx", code);
        let e = err(sb.umbrix(&["check", "main.urx"]));
        assert!(e.contains(message), "{code}\n{e}");
    }
    // Chains of calls do not take twice as long with each one.
    let chain = ".con(\"a\")".repeat(300);
    sb.write("main.urx", &format!("estructura Q {{ t: text = \"\"\naccion con(self, s: text) -> Q => Q {{ t: self.t + s }} }}\ndecir len(Q {{}}{chain}.t)"));
    assert_eq!(ok(sb.umbrix(&["run", "main.urx"])), "300\n");
}

/// Files that share names, in the places where they meet.
#[test]
fn names_of_other_files_do_not_get_in_the_way() {
    let sb = Sandbox::new();
    sb.write("medidas.urx", "fijo { ancho, alto } = { ancho: 2, alto: 3 }\ncontrato Forma { accion area(self) -> int }\naccion tamano() => ancho * alto\n");
    sb.write("puente.urx", "usar \"medidas\" como m\naccion doble() => m.tamano() * 2\n");
    let code = "usar \"medidas\" como m\nusar \"puente\"\nusar \"std/text\" como t\n\
        fijo ancho = 10\nfijo { palabras, alto } = { palabras: 7, alto: 1 }\n\
        estructura Cuadro: m.Forma { lado: int\naccion area(self) -> int => self.lado * self.lado }\n\
        accion medir(f: m.Forma) -> int => f.area()\n\
        decir [ancho, alto, palabras, m.tamano(), doble(), medir(Cuadro { lado: 4 }), m.ancho]\n";
    for command in [["run", "main.urx"], ["check", "main.urx"]] {
        sb.write("main.urx", code);
        ok(sb.umbrix(&command));
    }
    assert_eq!(ok(sb.umbrix(&["run", "main.urx"])), "[10, 1, 7, 6, 12, 16, 2]\n");
    for (code, message) in [
        ("usar \"puente\"\ndecir m.ancho", "'m'"),
        ("usar \"medidas\" como m\nfijo m = 1", "'m' ya es el nombre de un módulo"),
        ("usar \"medidas\" como m\nm.ancho = 1", "No se puede cambiar 'ancho' desde otro archivo"),
    ] {
        sb.write("main.urx", code);
        let e = err(sb.umbrix(&["check", "main.urx"]));
        assert!(e.contains(message), "{code}\n{e}");
    }
}

#[test]
fn each_file_has_its_own_names() {
    let sb = Sandbox::new();
    sb.write(
        "uno.urx",
        r#"
dato cuenta = 0
opciones Color { Rojo, Azul(tono: int) }
estructura Caja {
    v: int
    accion ver(self) -> text => "caja {self.v} {_secreto()}"
}
accion _secreto() => "s1"
accion leer(x: int = 2) -> int {
    cuenta += x
    dar cuenta
}
accion usa() => leer(1)
"#,
    );
    sb.write(
        "dos.urx",
        "accion leer() => \"dos\"\naccion _secreto() => \"s2\"\naccion otra() => _secreto()",
    );
    // A program may reuse the names of the library without breaking it, and the other way.
    let program = r#"
usar "std/collections"
usar "uno" como uno
usar "dos"
estructura Caja { otra: text }
accion unicos(x) => "mío"
accion len(x) => 99
accion usa(n) {
    fijo uno = { leer: \ { dar "local" } }
    dar uno.leer()
}
decir [unicos([1]), len([1]), mapear_paralelo([1, 2], \x => x), ultimo([4, 5])]
decir [uno.leer(), uno.leer(x: 5), uno.usa(), leer(), usa(1), otra(), uno.cuenta]
decir uno.Caja { v: 3 }.ver()
decir [uno.Caja { v: 3 }, Caja { otra: "x" }, type_of(uno.Caja { v: 1 })]
fijo c: uno.Color = uno.Color.Azul(7)
decir segun c { uno.Color.Rojo => "rojo", uno.Color.Azul(t) => "azul {t}" }
si verdadero {
    usar "dos" como otro
    decir otro.leer()
}
opciones Color { Rojo }
decir [uno.Color.Rojo == Color.Rojo, uno.Color.Rojo == uno.Color.Rojo, uno.Caja { v: 1 } == uno.Caja { v: 1 }]
"#;
    let expected = "[mío, 99, [1, 2], 5]\n[2, 7, 8, dos, local, s2, 8]\ncaja 3 s1\n\
                    [Caja { v: 3 }, Caja { otra: x }, Caja]\nazul 7\ndos\n[false, true, true]\n";
    assert_eq!(sb.run(program), expected);
    if has("node") {
        assert_eq!(web_output(&sb, "main.urx"), expected);
    }
    for (code, message) in [
        ("usar \"uno\"\nusar \"dos\"\nleer()", "está en \"uno\" y también en \"dos\""),
        ("usar \"uno\" como uno\nuno.lear()", "¿Quisiste decir 'leer'?"),
        ("usar \"uno\" como uno\nuno._secreto()", "no tiene '_secreto'"),
        ("usar \"uno\"\n_secreto()", "no definido '_secreto'"),
    ] {
        let e = sb.run_err(code);
        assert!(e.contains(message), "{code}\n{e}");
        assert!(!e.contains('\u{e000}'), "{e}");
    }
}

#[test]
fn errors_tell_which_actions_were_running() {
    let sb = Sandbox::new();
    let e = sb.run_err(
        "accion mitad(a: int, b: int) -> int => a / b\naccion calcular(x: int) -> int {\n dar mitad(x, 0)\n}\n\ndecir calcular(4)",
    );
    assert!(e.contains("División por cero"), "{e}");
    assert!(e.contains("en 'mitad', llamada desde main.urx:3"), "{e}");
    assert!(e.contains("en 'calcular', llamada desde main.urx:6"), "{e}");
    let e = sb.run_err("accion f(n: int) -> int => 1 / n + f(n - 1)\ndecir f(20)");
    assert!(e.contains("llamadas más"), "{e}");
}

#[test]
fn errors_point_to_the_file_where_they_happen() {
    let sb = Sandbox::new();
    sb.write("util.urx", "\n\naccion romper(x) => x.nada\n");
    let e = sb.run_err("usar \"util\"\nromper({ a: 1 })");
    assert!(e.contains("util.urx:3:"), "{e}");
    assert!(e.contains("accion romper"), "{e}");
    sb.write("util.urx", "accion mala( {\n");
    let e = sb.run_err("usar \"util\"\ndecir 1");
    assert!(e.contains("util.urx:1:"), "{e}");
}

#[test]
fn types_are_checked_in_programs_with_imports() {
    let sb = Sandbox::new();
    let e = sb.run_err("usar \"std/math\"\nfijo x: int = \"hola\"");
    assert!(e.contains("No se puede asignar 'text'"), "{e}");
    let e = sb.run_err("usar \"std/math\"\nfactorial(\"5\")");
    assert!(e.contains("Argumento incompatible"), "{e}");
    let e = sb.run_err("usar \"std/no_existe\"");
    assert!(e.contains("No se encontró el módulo 'std/no_existe'"), "{e}");
    // A module may use what the main program defines, and both may import each other.
    sb.write("util.urx", "usar \"main\"\naccion saluda() -> text => \"Hola {quien}\"");
    assert_eq!(
        sb.run("usar \"util\"\nfijo quien = \"Ana\"\ndecir saluda()"),
        "Hola Ana\n"
    );
}

#[test]
fn mistakes_are_found_before_running() {
    let sb = Sandbox::new();
    let cases = [
        ("decir math.sqtr(4)", "¿Quisiste decir 'sqrt'?"),
        ("decir fs.leer(\"a\")", "'fs' tiene: read"),
        ("decir ordenra([1])", "¿Quisiste decir 'ordenar'?"),
        ("decir upper(1)", "se esperaba 'text'"),
        ("decir math.sqrt(\"4\")", "se esperaba 'número'"),
        ("fijo x: text = math.floor(2.5)", "No se puede asignar 'int'"),
        (
            "estructura P {\n x: int,\n y: int = 0,\n z: text\n}\nP { y: 1 }",
            "Faltan campos en 'P': 'x', 'z'",
        ),
        (
            "opciones E { A, B, C }\nfijo e = E.A\nsegun e {\n E.A => decir 1\n}",
            "faltan casos de 'E': 'B', 'C'",
        ),
        ("opciones E { Alta, Baja }\ndecir E.Alto", "¿Quisiste decir 'Alta'?"),
        ("decir segun 3 { 3 => 1 }", "necesita un caso '_'"),
        // Values that may be missing
        ("accion f() -> int? => nulo\ndecir f() + 1", "puede ser 'nulo'"),
        ("accion f() -> text? => nulo\nfijo x: text = f()", "'text?' a 'x'"),
        ("estructura P { n: int }\naccion f() -> P? => nulo\ndecir f().n", "Usa '?.n'"),
        ("accion f(x: int) -> int {\n si x > 0 { dar 1 }\n}", "puede terminar sin dar nada"),
        // Options and patterns
        (
            "opciones F { C(r: float), P }\naccion a(f: F) -> float => segun f { F.C(r) => r }",
            "faltan casos de 'F': 'P'",
        ),
        ("opciones F { C(r: float) }\nsegun F.C(1.0) { F.C(a, b) => decir a }", "lleva 1 dato(s), no 2"),
        ("fijo n = 3\nsegun n { \"tres\" => decir n, _ => decir 0 }", "Este caso nunca ocurre"),
        // Calls
        ("accion f(alto: int) => alto\nf(alot: 1)", "¿Quisiste decir 'alto'?"),
        ("accion f<T>(a: T, b: T) -> T => a\nf(1, \"x\")", "se esperaba 'int', se obtuvo 'text'"),
        ("accion f(g: accion(int) -> text) => g(1)\nf(\\n => n + 1)", "Argumento incompatible"),
        ("map([\"a\"], \\s => s * 2)", "No se puede aplicar '*' entre 'text' y 'int'"),
        // Contracts and types
        (
            "contrato C { accion area(self) -> float }\nestructura X: C { l: float }",
            "le falta 'area' para cumplir",
        ),
        ("fijo x: string = \"a\"", "se escribe 'text'"),
        ("bucle i en 5 { decir i }", "bucle i en 0..n"),
        ("decir \"total: \" + 5", "usa la interpolación"),
        ("fijo dato = 1", "palabra del lenguaje"),
        ("accion f(a: int = \"x\") => a", "valor por defecto de 'a'"),
        ("accion f(a: int = 1, b: int) => a", "debe tener valor por defecto"),
        ("fijo x = si verdadero { 1 }", "necesita 'sino'"),
        ("accion f(a: int, b: int = 1) => a\nf()", "entre 1 y 2 argumento(s)"),
        ("decir 'hola'", "comillas simples"),
    ];
    for (code, expected) in cases {
        let e = sb.run_err(code);
        assert!(e.contains(expected), "{code}\n{e}");
    }
}

#[test]
fn a_case_knows_what_the_ones_before_it_took() {
    let sb = Sandbox::new();
    let out = sb.run(
        "accion f(n: int?) -> int => segun n {\n nulo => 0\n 5 => 1\n _ => n + 1\n}\n\
         accion g(n: int?) -> int {\n segun 1 {\n 1 si n != nulo => dar n + 1\n _ => dar 0\n }\n}\n\
         decir [f(nulo), f(5), f(7), g(2), g(nulo)]",
    );
    assert_eq!(out, "[0, 1, 8, 3, 0]\n");
    for code in [
        "accion f(n: int?) -> int => segun n {\n 1 => 2\n _ => n + 1\n}",
        "accion f(n: int?) -> int => segun n {\n nulo si 1 > 2 => 2\n _ => n + 1\n}",
    ] {
        let e = sb.run_err(code);
        assert!(e.contains("puede ser 'nulo'"), "{code}\n{e}");
    }
}

#[test]
fn errors_mark_the_exact_letters() {
    let sb = Sandbox::new();
    for (code, place, marks) in [
        ("fijo ñandú = 1\nñandú = 2", "main.urx:2:1", " | ^^^^^\n"),
        ("fijo x = \"\"\"\n    uno\n    {nada}\"\"\"", "main.urx:3:6", " |      ^^^^\n"),
        ("decir \"añ {upper(\"b {nada}\")}\"", "main.urx:1:22", " |                      ^^^^\n"),
    ] {
        let e = sb.run_err(code);
        assert!(e.contains(place), "{code}\n{e}");
        assert!(e.contains(marks), "{code}\n{e}");
    }
    // Messages keep what the program says, whatever the names of its files.
    let e = sb.run_err("fallar(\"mide 7·2 cm\")");
    assert!(e.contains("mide 7·2 cm\n"), "{e}");
}

#[test]
fn private_types_work_inside_their_file() {
    let sb = Sandbox::new();
    sb.write(
        "m.urx",
        "estructura _Caja { v: int }\nopciones _E { A(n: int), B }\n\
         accion abrir() -> int => segun _E.A(_Caja { v: 3 }.v) {\n _E.A(n) => n\n _E.B => 0\n}",
    );
    assert_eq!(sb.run("usar \"m\"\ndecir abrir()"), "3\n");
}

#[test]
fn tasks_give_results_and_errors_back() {
    let sb = Sandbox::new();
    let out = sb.run(
        "fijo t = paralelo { time.sleep(200)\n dar [1, { a: \"ñ\" }] }\n\
         fijo inicio = time.now()\n\
         esperar(map(0..5, \\_i => paralelo { time.sleep(300) }))\n\
         decir time.now() - inicio < 1200\n\
         decir esperar(t)\n\
         decir intentar(\\() => esperar(paralelo { fallar(\"roto\") })).error",
    );
    assert_eq!(out, "true\n[1, { a: ñ }]\nroto\n");
    // An error that nobody waits for is still shown.
    sb.write("main.urx", "fijo t = paralelo { fallar(\"perdido\") }\ndecir 1");
    let out = sb.umbrix(&["run", "main.urx"]);
    assert!(lines(&out.stderr).contains("[paralelo] perdido"));
}

#[test]
fn programs_receive_arguments_and_manage_folders() {
    let sb = Sandbox::new();
    sb.write("main.urx", "decir os.args()");
    let args = ["run", "main.urx", "uno", "dos tres"];
    assert_eq!(ok(sb.umbrix(&args)), "[uno, dos tres]\n");
    let out = sb.run(
        "fs.mkdir(\"a/b\")\nfs.append(\"a/b/x.txt\", \"1\")\nfs.append(\"a/b/x.txt\", \"2\")\n\
         decir fs.read(\"a/b/x.txt\")\n\
         decir intentar(\\() => fs.remove_dir(\"a\")).ok\n\
         fs.remove_dir(\"a\", verdadero)\n\
         decir fs.exists(\"a\")\n\
         decir intentar(\\() => fs.remove_dir(\".\", verdadero)).ok\n\
         decir intentar(\\() => fs.remove_dir(\"..\", verdadero)).ok",
    );
    assert_eq!(out, "12\nfalse\nfalse\nfalse\nfalse\n");
    assert!(sb.path("main.urx").exists());
}

#[cfg(unix)]
#[test]
fn dates_follow_the_local_time_zone() {
    let sb = Sandbox::new();
    sb.write(
        "main.urx",
        r#"
usar "std/datetime"
fijo ms = time.parse("2026-12-25T01:30:00Z")
decir time.format(ms, "YYYY-MM-DD HH:mm")
# Días seguidos durante un año, incluidos los cambios de hora de medianoche.
dato fecha = "2026-01-01"
dato saltos = 0
bucle 365 {
    fijo siguiente = fecha_sumar(fecha, 1)
    si fecha_diferencia(fecha, siguiente) != 1 || fecha_normal(siguiente) != siguiente {
        saltos += 1
    }
    fecha = siguiente
}
decir "{fecha} {saltos}"
"#,
    );
    for (zone, expected) in [
        ("America/Santiago", "2026-12-24 22:30\n2027-01-01 0\n"),
        ("Asia/Tokyo", "2026-12-25 10:30\n2027-01-01 0\n"),
    ] {
        let out = sb
            .command(env!("CARGO_BIN_EXE_umbrix"))
            .env("TZ", zone)
            .args(["run", "main.urx"])
            .output()
            .unwrap();
        // Minimal systems have no time zone data; the date arithmetic must work anyway.
        let out = ok(out);
        if Path::new("/usr/share/zoneinfo").join(zone).exists() {
            assert_eq!(out, expected, "{zone}");
        }
        assert!(out.ends_with("2027-01-01 0\n"), "{zone}: {out}");
    }
}

#[cfg(unix)]
#[test]
fn schedules_survive_the_days_when_clocks_change() {
    let zone = "America/Santiago";
    if !Path::new("/usr/share/zoneinfo").join(zone).exists() {
        return;
    }
    let sb = Sandbox::new();
    // There, 2026-09-06 begins at 01:00 instead of midnight, and 23:00 to 24:00 of 2026-04-04 happens
    // twice.
    sb.write(
        "main.urx",
        r#"
usar "std/cron"
accion ver(horario, desde: text, cuantas: int) {
    fijo momentos = cron_proximas(horario, cuantas, time.parse(desde))
    decir map(momentos, \m => time.format(m, "DD HH:mm"))
}
ver("00:30", "2026-09-05 12:00", 2)
ver("cada 30 minutos", "2026-09-05 23:20", 3)
ver("23:30", "2026-04-04 12:00", 2)
ver("cada hora a los 30", "2026-04-04 22:10", 3)
"#,
    );
    let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
    let out = ok(cmd.env("TZ", zone).args(["run", "main.urx"]).output().unwrap());
    assert_eq!(
        out,
        "[06 01:30, 07 00:30]\n[05 23:30, 06 01:00, 06 01:30]\n[04 23:30, 05 23:30]\n\
         [04 22:30, 04 23:30, 04 23:30]\n"
    );
}

#[test]
fn test_command_runs_every_test_and_reports_failures() {
    let sb = Sandbox::new();
    assert!(err(sb.umbrix(&["test"])).contains("No se encontraron pruebas"));
    let suite = |n: i32| {
        format!("usar \"std/test\"\ntest_igual(\"suma\", 1 + 1, {n})\ntest_resumen()")
    };
    sb.write("tests/buena.urx", &suite(2));
    sb.write("otra/calculo_test.urx", &suite(2));
    sb.write("otra/normal.urx", "fallar(\"no es una prueba\")");
    let out = ok(sb.umbrix(&["test"]));
    assert!(out.contains("2 archivo(s): 2 correctos"), "{out}");
    sb.write("tests/mala.urx", &suite(3));
    let out = sb.umbrix(&["test"]);
    assert_eq!(out.status.code(), Some(1));
    let text = lines(&out.stdout);
    assert!(text.contains("[FALLA]") && text.contains("esperado: '3', obtenido: '2'"), "{text}");
}

#[test]
fn undefined_environment_variables_can_be_rescued() {
    let sb = Sandbox::new();
    assert_eq!(
        sb.run("decir os.env(\"UMBRIX_NO_DEFINIDA\") ?? \"defecto\""),
        "defecto\n"
    );
}

// ---------- Security of the standard library ----------

#[test]
fn passwords_are_salted_and_old_accounts_are_upgraded() {
    let sb = Sandbox::new();
    sb.write(
        "u.json",
        r#"[{"creado":1,"hash":"ux$10$321oterces","usuario":"mariana"}]"#,
    );
    let out = sb.run(
        r#"
usar "std/auth"
decir auth_registrar("u.json", "ana", "secreto123").ok
decir auth_registrar("u.json", "ana", "x").ok
decir auth_login("u.json", "mariana", "mala").ok
decir auth_login("u.json", "mariana", "secreto123").ok
decir auth_login("u.json", "mariana", "secreto123").ok
fijo a = auth_login("u.json", "ana", "secreto123")
fijo b = auth_login("u.json", "ana", "secreto123")
decir a.token != b.token && len(a.token) > 40
"#,
    );
    assert_eq!(out, "true\nfalse\nfalse\ntrue\ntrue\ntrue\n");
    let db = sb.read("u.json");
    assert!(!db.contains("321oterces") && !db.contains("secreto123"));
    assert_eq!(db.matches("pbkdf2-sha256$600000$").count(), 2);
}

#[test]
fn sessions_expire() {
    let sb = Sandbox::new();
    sb.write(
        "s.json",
        r#"[{"token":"vieja","usuario":"ana","rol":"admin","creado":1000}]"#,
    );
    let out = sb.run(
        r#"
usar "std/session"
decir session_leer("s.json", "vieja").ok
fijo nueva = session_crear("s.json", "ana", "admin")
decir session_leer("s.json", nueva.token).sesion.usuario
"#,
    );
    assert_eq!(out, "false\nana\n");
    assert!(!sb.read("s.json").contains("vieja"));
}

#[cfg(unix)]
#[test]
fn saving_a_file_keeps_who_can_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let sb = Sandbox::new();
    sb.write("privado/s.json", "[]");
    sb.write("privado/t.json", "[]");
    for name in ["privado/s.json", "privado/t.json"] {
        fs::set_permissions(sb.path(name), fs::Permissions::from_mode(0o600)).unwrap();
    }
    std::os::unix::fs::symlink("privado/s.json", sb.path("s.json")).unwrap();
    sb.run("usar \"std/session\"\nsession_crear(\"s.json\", \"ana\", \"admin\")");
    if has("node") {
        sb.write("main.urx", "fs.replace(\"privado/t.json\", \"[1]\")");
        ok(node_run(&sb, "main.urx", &[], ""));
        assert_eq!(sb.read("privado/t.json"), "[1]");
    }
    let mode = |name| fs::metadata(sb.path(name)).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode("privado/s.json"), mode("privado/t.json")), (0o600, 0o600));
    assert!(fs::symlink_metadata(sb.path("s.json")).unwrap().is_symlink());
    assert!(sb.read("privado/s.json").contains("ana"));
    assert_eq!(fs::read_dir(sb.path("privado")).unwrap().count(), 2, "quedó un archivo temporal");
}

#[test]
fn damaged_databases_are_never_overwritten() {
    let sb = Sandbox::new();
    let damaged = r#"[{"a":1},{"a":2}"#;
    sb.write("d.json", damaged);
    let e = sb.run_err("usar \"std/db\"\ndb_insertar(db_abrir(\"d.json\"), { a: 3 })");
    assert!(e.contains("JSON inválido"), "{e}");
    assert_eq!(sb.read("d.json"), damaged);
}

#[test]
fn data_reaches_python_intact() {
    if !has("python") && !has("python3") {
        return;
    }
    let sb = Sandbox::new();
    let out = sb.run(
        r#"
usar "std/interop"
fijo raro = { a: "O'Brien \"Ñandú\" 🚀\n'''", b: [1, 2.5, verdadero] }
decir json.parse(py_run("import json; print(json.dumps(" + py_valor(raro) + "))")) == raro
"#,
    );
    assert_eq!(out, "true\n");
}

#[test]
fn scripts_of_the_library_ignore_the_python_files_of_the_folder() {
    if !has("python") && !has("python3") {
        return;
    }
    let sb = Sandbox::new();
    for name in ["json", "zipfile", "base64"] {
        sb.write(&format!("{name}.py"), "import sys\nprint('CODIGO AJENO')\nsys.exit(0)\n");
    }
    sb.write("mio.py", "VALOR = 7\n");
    let program = r#"
usar "std/zip"
usar "std/excel"
usar "std/interop"
decir zip_crear(["mio.py"], "z.zip")
decir zip_listar("z.zip")
decir contains(excel_exportar(["a"], [{ a: "=1+1" }], "s.xlsx"), "AJENO")
# Los guiones de la persona sí pueden usar los suyos.
decir py_run("import mio; print(mio.VALOR)")
"#;
    sb.write("main.urx", program);
    // Windows adds the whole path of the folder to where Python looks; the others, nothing.
    for path in ["", sb.path("").to_str().unwrap()] {
        let run = sb.command(env!("CARGO_BIN_EXE_umbrix")).args(["run", "main.urx"]).env("PYTHONPATH", path).output();
        assert_eq!(ok(run.unwrap()), "OK\n[mio.py]\nfalse\n7\n");
    }
}

#[test]
fn spreadsheets_do_not_run_what_a_person_wrote() {
    let sb = Sandbox::new();
    let python = ["python3", "python"].into_iter().find(|p| has(p));
    let kinds = |file: &str| {
        let script = format!(
            "import openpyxl; print([c.data_type for c in next(openpyxl.load_workbook('{file}').active.iter_rows(min_row=2))])"
        );
        let out = sb.command(python.unwrap()).args(["-c", &script]).output().unwrap();
        ok(out).trim().to_string()
    };
    let out = sb.run(
        r#"
usar "std/excel"
fijo filas = [{ a: "=1+1", b: "x", c: -5 }]
decir excel_exportar(["a", "b", "c"], filas, "texto.xlsx")
decir excel_exportar(["a", "b", "c"], filas, "formula.xlsx", formulas: verdadero)
"#,
    );
    assert_eq!(out, "OK\nOK\n");
    // Checked with another program, when it is there.
    let installed = |p: &str| {
        let out = sb.command(p).args(["-c", "import openpyxl"]).output();
        out.is_ok_and(|o| o.status.success())
    };
    if python.is_some_and(installed) {
        assert_eq!(kinds("texto.xlsx"), "['s', 's', 'n']");
        assert_eq!(kinds("formula.xlsx"), "['f', 's', 'n']");
    }
}

#[test]
fn sqlite_works_without_python() {
    let sb = Sandbox::new();
    sb.write(
        "main.urx",
        r#"
usar "std/sql"
fijo raro = "O'Brien \"Ñandú\" 🚀\n'); DROP TABLE t; --"
decir sql_exec("a.db", "CREATE TABLE t (n TEXT, v INTEGER)")
decir sql_exec_params("a.db", "INSERT INTO t VALUES (?, ?)", [raro, 7])
decir sql_exec("a.db", "INSERT INTO t VALUES (\"José 'Pepe'\", 1)")
fijo filas = sql_query_params("a.db", "SELECT * FROM t WHERE n = ?", [raro])
decir "{len(filas)} {filas[0].v} {filas[0].n == raro}"
decir sql_query("a.db", "SELECT n FROM t WHERE v = 1")
decir starts_with(sql_exec("a.db", "SELECT * FROM nada"), "[Error SQL]")
decir intentar(\() => sql_query("a.db", "SELECT * FROM nada")).ok
"#,
    );
    let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
    // Nothing else can be found: neither Python nor any other tool.
    let out = cmd
        .env("PATH", sb.root.join("vacio"))
        .args(["run", "main.urx"])
        .output()
        .unwrap();
    assert_eq!(
        ok(out),
        "OK\nOK\nOK\n1 7 true\n[{ n: José 'Pepe' }]\ntrue\nfalse\n"
    );
}

#[test]
fn interface_helpers_escape_text() {
    let sb = Sandbox::new();
    let out = sb.run(
        r#"
usar "std/ui"
usar "std/csv"
usar "std/web"
fijo x = "<img src=x onerror=alert(1)>"
decir ui_card(x, "<b>cuerpo</b>")
decir p(x)
decir csv_tabla_html(["n"], [{ n: x }])
decir pagina_html(x, "").body
"#,
    );
    assert!(!out.contains("<img"), "{out}");
    assert!(out.contains("<b>cuerpo</b>"));
}

// ---------- Modules, packages and distribution ----------

const USES_STD: &str = "usar \"std/math\"\ndecir factorial(5)\n";

#[test]
fn the_library_travels_inside_the_program() {
    let sb = Sandbox::new();
    fs::remove_dir_all(sb.root.join("home")).unwrap();
    sb.write("main.urx", USES_STD);
    for command in ["run", "vm"] {
        assert_eq!(ok(sb.umbrix(&[command, "main.urx"])), "120\n", "{command}");
    }
    if has("rustc") {
        let exe = sb.path("nativo.exe");
        ok(sb.umbrix(&["build", "main.urx", "-o", exe.to_str().unwrap()]));
        assert_eq!(ok(sb.command(&exe).output().unwrap()), "120\n");
    }
}

#[test]
fn native_build_always_makes_a_program() {
    let sb = Sandbox::new();
    sb.write("main.urx", "fijo r = int(\"x\") or 3\ndecir r");
    // It cannot be translated, so it carries the engine with it.
    let out = ok(sb.umbrix(&["build", "main.urx", "-o", "x.exe"]));
    assert!(out.contains("rescate de errores"), "{out}");
    assert_eq!(ok(sb.command(sb.path("x.exe")).output().unwrap()), "3\n");
    if !has("rustc") {
        return;
    }
    sb.write(
        "main.urx",
        r#"
accion rol(r: text) -> int {
    segun r {
        "admin" => dar 1
        "editor" => dar 2
        _ => dar 3
    }
    dar 0
}
fijo a = "admin"
decir rol(a)
decir rol(a) + rol("editor") + rol("x")
"#,
    );
    let exe = sb.path("x.exe");
    ok(sb.umbrix(&["build", "main.urx", "-o", exe.to_str().unwrap()]));
    assert_eq!(ok(sb.command(&exe).output().unwrap()), "1\n6\n");
    // Its errors are the same, and never a wrong number.
    for (code, message) in [
        ("accion f(a: int, b: int) -> int => a / b\ndecir f(1, 0)", "División por cero"),
        ("dato x = 9223372036854775807\nx += 1\ndecir x", "no cabe en un 'int'"),
        ("fijo xs = [1]\ndato i = 3\ni += 1\ndecir xs[i]", "Índice fuera de rango"),
        ("fijo cero = 0.0\ndecir 1.0 / cero", "División por cero"),
        ("fijo cero = 0.0\ndecir 5.5 % cero", "Módulo por cero"),
    ] {
        sb.write("main.urx", code);
        let built = ok(sb.umbrix(&["build", "main.urx", "-o", "x.exe"]));
        assert!(built.contains("Compilado nativamente"), "{built}");
        let e = err(sb.command(sb.path("x.exe")).output().unwrap());
        assert!(e.contains(message), "{code}: {e}");
        assert!(!e.contains("panicked"), "{e}");
    }
}

/// Whatever way a program is compiled, it gives the same.
#[test]
fn native_programs_share_and_default_like_the_others() {
    let sb = Sandbox::new();
    for code in [
        "accion poner(xs: [int]) {\n    dato ys = xs\n    ys[0] = 9\n}\ndato l = [1, 2]\nponer(l)\ndecir l[0]",
        "estructura P { x: int }\naccion misma(p: P) -> P { dar p }\ndato p = P { x: 1 }\ndato q = misma(p)\nq.x = 5\ndecir p.x",
        "accion f(a: int, b: int = a * 2) -> int => a + b\nfijo a = 100\ndecir f(1)",
        "fijo base = 10\naccion f(x: int = base) -> int => x\naccion g() -> int {\n    fijo base = 1\n    dar f() + base\n}\ndecir g()",
    ] {
        sb.write("main.urx", code);
        let expected = ok(sb.umbrix(&["run", "main.urx"]));
        ok(sb.umbrix(&["build", "main.urx", "-o", "x.exe"]));
        let out = ok(sb.command(sb.path("x.exe")).output().unwrap());
        assert_eq!(out, expected, "{code}");
    }
}

#[test]
fn installed_packages_can_be_imported() {
    let sb = Sandbox::new();
    sb.write(".umbrix_modules/saludos/lib.urx", "usar \"interno\"\naccion hola() => base()");
    sb.write(".umbrix_modules/saludos/interno.urx", "accion base() => \"hola\"");
    sb.write(".umbrix_modules/otro/umbrix.toml", "[project]\nentry = \"src/x.urx\"\n");
    sb.write(".umbrix_modules/otro/src/x.urx", "accion adios() => \"adiós\"");
    sb.write(
        "src/main.urx",
        "usar \"saludos\"\nusar \"otro\"\ndecir hola() + adios()",
    );
    assert_eq!(ok(sb.umbrix(&["run", "src/main.urx"])), "holaadiós\n");
    assert!(err(sb.umbrix(&["add", "saludos"])).contains("registro central"));
}

#[test]
fn programs_do_not_load_code_from_the_current_folder() {
    let sb = Sandbox::new();
    let foreign = "decir \"CODIGO AJENO\"\naccion factorial(n: int) => 0\naccion mcd(a: int, b: int) => 0";
    // `std/collections` uses `std/math` from inside the program.
    let program = "usar \"std/math\"\nusar \"std/collections\"\ndecir factorial(5)";
    sb.write("mio/main.urx", program);
    for file in ["std/math.urx", "std/text.urx", ".umbrix_modules/util/lib.urx"] {
        sb.write(&format!("ajena/{file}"), foreign);
    }
    sb.write("ajena/umbrix.toml", "[project]\n");
    let in_folder = |folder: &str, args: &[&str]| {
        let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
        cmd.current_dir(sb.path(folder)).args(args).output().unwrap()
    };
    assert_eq!(ok(in_folder("ajena", &["run", "../mio/main.urx"])), "120\n");
    sb.write("mio/paquete.urx", "usar \"util\"");
    assert!(err(in_folder("ajena", &["run", "../mio/paquete.urx"])).contains("No se encontró el módulo 'util'"));

    if has("node") {
        let compiler = repo().join("compiler/main.urx");
        let compiler = compiler.to_str().unwrap();
        ok(in_folder("ajena", &["run", compiler, "../mio/main.urx", "-o", "../salida.js"]));
        let out = sb.command("node").arg(sb.path("salida.js")).output().unwrap();
        assert_eq!(ok(out), "120\n");
    }

    // A project may have its own version, and only a project.
    sb.write("mio/std/math.urx", "accion factorial(n: int) => \"la mía\"");
    assert_eq!(ok(in_folder("ajena", &["run", "../mio/main.urx"])), "120\n");
    sb.write("mio/umbrix.toml", "[project]\n");
    assert_eq!(ok(in_folder("ajena", &["run", "../mio/main.urx"])), "la mía\n");
}

#[test]
fn a_program_is_never_replaced_by_its_result() {
    let sb = Sandbox::new();
    let program = "decir json.stringify([1])";
    sb.write("programa", program);
    let mut cases: Vec<&[&str]> = vec![
        &["bundle", "programa", "-o", "programa"],
        &["build", "programa", "-o", "programa"],
        &["build", "--web", "programa", "-o", "./programa"],
        &["build", "--node", "programa", "-o", "programa"],
    ];
    if cfg!(not(windows)) {
        // There the result is called `programa.exe`.
        cases.extend([&["bundle", "programa"][..], &["build", "programa"]]);
    }
    for args in cases {
        let e = err(sb.umbrix(args));
        assert!(e.contains("reemplazaría a tu programa") && e.contains("-o"), "{e}");
        assert_eq!(sb.read("programa"), program, "{args:?}");
    }
    ok(sb.umbrix(&["bundle", "programa", "-o", "otro.exe"]));
}

#[test]
fn bundles_run_alone_with_their_own_modules() {
    let sb = Sandbox::new();
    sb.write("app/partes/util.urx", "accion parte() => \"parte\"");
    sb.write("datos.txt", "dato");
    sb.write(
        "app/main.urx",
        r#"
usar "std/math"
usar "partes/util"
fijo carpeta = os.env("UMBRIX_BUNDLE_DIR")
decir "{parte()} {factorial(4)}"
decir fs.read(path.join(carpeta, "datos.txt"))
fs.write("carpeta.txt", carpeta)
fs.write("permisos.txt", (os.run("stat", ["-c", "%a", carpeta]) ?? { salida: "" }).salida)
os.exit(3)
"#,
    );
    let exe = sb.path("salida/app.exe");
    ok(sb.umbrix(&[
        "bundle",
        "app/main.urx",
        "-o",
        exe.to_str().unwrap(),
        "--asset",
        "datos.txt",
    ]));
    // A folder called `std` next to the user must not replace the app's own library.
    sb.write("std/math.urx", "accion factorial(n: int) -> int => 0");
    fs::remove_dir_all(sb.path("app")).unwrap();
    fs::remove_dir_all(sb.root.join("home")).unwrap();
    let out = sb.command(&exe).output().unwrap();
    assert_eq!(lines(&out.stdout), "parte 24\ndato\n", "{}", lines(&out.stderr));
    assert_eq!(out.status.code(), Some(3));
    assert!(!Path::new(&sb.read("carpeta.txt")).exists());
    if cfg!(target_os = "linux") {
        assert_eq!(sb.read("permisos.txt"), "700\n");
    }
    let e = err(sb.umbrix(&["bundle", "datos.urx", "--asset", "../x"]));
    assert!(e.contains("No se encontró"), "{e}");
}

// ---------- Web server ----------

struct Server {
    child: Child,
    port: u16,
}

impl Server {
    fn start(sb: &Sandbox, routes: &str, options: &str) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        sb.write(
            "server.urx",
            &format!("usar \"std/web\"\n{routes}\nweb.serve({port}, rutas{options})\n"),
        );
        let mut child = sb
            .command(env!("CARGO_BIN_EXE_umbrix"))
            .args(["run", "server.urx"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // It says so when it is ready. Trying to connect may reach someone else's port.
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("escuchando") {
            line.clear();
            let read = output.read_line(&mut line).unwrap();
            assert!(read > 0, "el servidor no arrancó");
        }
        // The rest is read too, so the server never waits for this.
        std::thread::spawn(move || std::io::copy(&mut output, &mut std::io::sink()));
        Self { child, port }
    }

    fn connect(&self) -> TcpStream {
        let s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s
    }

    /// Sends these bytes as they are and returns the whole answer.
    fn raw(&self, request: &[u8]) -> String {
        let mut s = self.connect();
        s.write_all(request).unwrap();
        let mut answer = Vec::new();
        s.read_to_end(&mut answer).unwrap();
        String::from_utf8(answer).unwrap()
    }

    fn get(&self, path: &str) -> String {
        self.raw(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
    }

    /// Sends a raw request (adding Host) and returns head and body.
    fn send(&self, first_line: &str, headers: &str, body: &str) -> (String, Vec<u8>) {
        let mut s = self.connect();
        write!(
            s,
            "{first_line} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        )
        .unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (
            String::from_utf8_lossy(&raw[..split]).to_string(),
            raw[split + 4..].to_vec(),
        )
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const ROUTES: &str = r#"
fijo rutas = {
    "GET /": \req => "{req.headers["x-prueba"]} {req.cookies["sesion"]}",
    "GET /entrar": \req => con_cookie(con_cookie(web.text("ok"), "sesion", "abc"), "tema", "claro"),
    "GET /img": \req => web.file("img.png"),
    "GET /error": \req => req.nada,
    "GET /ir": \req => redirigir("/"),
    "GET /hecho": \req => enviar_archivo("año \"1\"\r\nX-Mala: 1.png", bytes.de_lista([0, 255, 13, 10])),
    "POST /eco": \req => req.body
}
"#;

#[test]
fn server_handles_headers_cookies_and_binary_files() {
    let sb = Sandbox::new();
    let png = [0x89, b'P', b'N', b'G', 0, 0xff, 0xfe];
    fs::write(sb.path("img.png"), png).unwrap();
    let routes = ROUTES.replace(
        r#""{req.headers["x-prueba"]} {req.cookies["sesion"]}""#,
        r#"join([req.headers["x-prueba"], req.cookies["sesion"]], " ")"#,
    );
    let server = Server::start(&sb, &routes, "");

    let (head, body) = server.send("GET /", "X-Prueba: hola\r\nCookie: a=b; sesion=abc\r\n", "");
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body, b"hola abc");
    assert!(!head.contains("Access-Control"), "{head}");

    let (head, _) = server.send("GET /entrar", "", "");
    assert_eq!(head.matches("Set-Cookie: ").count(), 2, "{head}");
    assert!(head.contains("sesion=abc; Path=/; HttpOnly"));

    let (head, body) = server.send("GET /img", "", "");
    assert!(head.contains("Content-Type: image/png"));
    assert_eq!(body, png);
    let (head, body) = server.send("HEAD /img", "", "");
    assert!(head.contains("Content-Length: 7") && body.is_empty());

    // Made on the spot, with a name that tries to add a header.
    let (head, body) = server.send("GET /hecho", "", "");
    assert!(head.contains("Content-Type: image/png") && head.contains("filename*=UTF-8''a%C3%B1o"), "{head}");
    assert!(!head.contains("\nX-Mala"), "{head}");
    assert_eq!(body, [0, 255, 13, 10]);

    assert!(server.send("GET /ir", "", "").0.contains("303 See Other"));
    // What failed is only for whoever runs the server.
    let (head, body) = server.send("GET /error", "", "");
    let body = String::from_utf8(body).unwrap();
    assert!(head.contains("500 Internal") && !body.contains("nada") && body.contains("consola"), "{body}");
    assert!(server.send("GET /nada", "", "").0.contains("404 Not Found"));
    let (_, body) = server.send("POST /eco", "", "añ");
    assert_eq!(body, "añ".as_bytes());
}

#[test]
fn servers_with_workers_answer_several_at_once() {
    let sb = Sandbox::new();
    let routes = r#"
        fs.mkdir("dentro")
        accion lento(req) {
            fs.write("dentro/{req.params.n}", "")
            # Solo sigue cuando las cuatro peticiones están adentro a la vez.
            dato intentos = 0
            bucle mientras len(fs.list("dentro")) < 4 && intentos < 400 {
                time.sleep(20)
                intentos += 1
            }
            si intentos == 400 { dar "nadie más entró" }
            dar "listo {req.params.n}"
        }
        fijo rutas = { "GET /lento/:n": lento, "GET /falla": \req => 1 / 0 }"#;
    let server = Server::start(&sb, routes, ", { obreros: 4 }");
    let answers: Vec<String> = std::thread::scope(|scope| {
        let ask = |n| {
            let server = &server;
            scope.spawn(move || server.get(&format!("/lento/{n}")))
        };
        let asked: Vec<_> = (0..4).map(ask).collect();
        asked.into_iter().map(|a| a.join().unwrap()).collect()
    });
    for (n, answer) in answers.iter().enumerate() {
        assert!(answer.ends_with(&format!("listo {n}")), "{answer}");
    }
    assert!(server.get("/falla").starts_with("HTTP/1.1 500"));
}

#[test]
fn files_sent_from_a_page_are_received_and_kept() {
    let sb = Sandbox::new();
    let routes = r#"
        usar "std/upload"
        accion subir(req) {
            fijo r = upload_recibir(req, "foto", "fotos", ["png"], 100)
            si !r.ok => dar web.status(422, r.error)
            fijo antes = req.files[0].path
            dar "{req.form.nota}|{r.original}|{r.bytes}|{fs.read_bytes(r.ruta)}|{fs.read_bytes(antes) == fs.read_bytes(r.ruta)}|{antes}"
        }
        fijo rutas = {
            "POST /subir": subir,
            "POST /datos": \req => "{req.form}|{req.files}|{req.body}",
            "GET /existe": \req => fs.exists(req.query.ruta)
        }"#;
    let server = Server::start(&sb, routes, ", { max_mb: 1 }");
    let send = |path: &str, kind: &str, body: &[u8]| {
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        server.raw(&[head.as_bytes(), body].concat())
    };
    let multipart = |name: &str, data: &[u8]| {
        let mut body = b"--XY\r\nContent-Disposition: form-data; name=\"nota\"\r\n\r\n\xc3\xa1\r\n--XY\r\n".to_vec();
        body.extend(format!("Content-Disposition: form-data; name=\"foto\"; filename=\"{name}\"\r\n\r\n").bytes());
        body.extend(data);
        body.extend(b"\r\n--XY--\r\n");
        send("/subir", "multipart/form-data; boundary=XY", &body)
    };
    let kept = multipart("../../mi foto.PNG", b"\x00\xff\r\n-");
    let (rest, temporary) = kept.rsplit_once('|').unwrap();
    assert!(rest.ends_with("á|mi foto.PNG|5|[0, 255, 13, 10, 45]|true"), "{kept}");
    // The copy of the server leaves with the request.
    assert!(server.get(&format!("/existe?ruta={temporary}")).ends_with("false"));
    assert!(multipart("a.exe", b"x").ends_with("Extensión no permitida: exe"));
    assert!(multipart("a.png", &[0; 101]).ends_with("El archivo es demasiado grande"));
    assert!(send("/subir", "multipart/form-data; boundary=XY", b"--XY\r\nroto").starts_with("HTTP/1.1 400"));
    let form = send("/datos", "application/x-www-form-urlencoded", b"a=1&b=%C3%A1");
    assert!(form.ends_with("{ a: 1, b: á }|[]|a=1&b=%C3%A1"), "{form}");
    assert!(send("/datos", "text/plain", &[b'a'; 1024 * 1024 + 1]).starts_with("HTTP/1.1 413"));
}

#[test]
fn unknown_server_options_are_explained() {
    let sb = Sandbox::new();
    for (options, message) in [
        ("{ obrero: 2 }", "no tiene la opción 'obrero'"),
        ("{ obreros: 0 }", "'obreros' de web.serve() va de 1 a 64"),
        ("{ direccion: \"aqui\" }", "debe ser como \"0.0.0.0\""),
    ] {
        sb.write("a.urx", &format!("web.serve(0, \\req => \"\", {options})\n"));
        let out = sb.umbrix(&["run", "a.urx"]);
        assert!(!out.status.success());
        let error = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn http_client_and_routes_with_parameters() {
    let sb = Sandbox::new();
    let routes = r#"
usar "std/router"
dato rutas = router_nuevo()
router_get(rutas, "/u/:id", \req => join(["get", req.params.id, req.query["q"] ?? "-"], " "))
router_get(rutas, "/u/nuevo", \_req => "exacta")
router_put(rutas, "/u/:id", \req => "put {req.params.id} {req.body} {req.headers["x-a"]}")
router_delete(rutas, "/u/:id", \_req => web.status(410, "ya no está"))
router_post(rutas, "/form", \req => web.form(req.body).nombre)
router_get(rutas, "/lento", \_req => time.sleep(3000))
rutas["*"] = \req => con_cabecera(web.status(404, "nada"), "X-Ruta", req.path)
"#;
    let server = Server::start(&sb, routes, "");
    let out = sb.run(&format!(
        r#"
fijo u = "http://127.0.0.1:{}"
decir http.get(u + "/u/a%20b?q=c+d")
decir http.get(u + "/u/nuevo")
decir http.put(u + "/u/7", {{ x: 1 }}, {{ "X-A": "sí" }})
decir http.post(u + "/form", "nombre=Jos%C3%A9+P", {{ "Content-Type": "application/x-www-form-urlencoded" }})
fijo r = http.request("DELETE", u + "/u/7")
decir [r.status, r.ok, r.body, r.headers["content-type"]]
fijo n = http.request("GET", u + "/otra")
decir [n.status, n.headers["x-ruta"]]
decir http.request("HEAD", u + "/u/1").status
decir intentar(\() => http.request("GET", u + "/lento", {{ timeout: 0.3 }})).ok
decir intentar(\() => http.get("file:///etc/passwd")).ok
"#,
        server.port
    ));
    assert_eq!(
        out,
        "get a b c d\nexacta\nput 7 {\"x\":1} sí\nJosé P\n\
         [410, false, ya no está, text/plain; charset=utf-8]\n[404, /otra]\n200\nfalse\nfalse\n"
    );
}

#[test]
fn an_idle_client_does_not_block_the_others() {
    let sb = Sandbox::new();
    let server = Server::start(&sb, "accion rutas(req) => req.path", "");
    let idle: Vec<TcpStream> = (0..5).map(|_| server.connect()).collect();
    let start = Instant::now();
    assert_eq!(server.send("GET /hola", "", "").1, b"/hola");
    assert!(start.elapsed() < Duration::from_secs(5));
    drop(idle);
}

#[test]
fn other_websites_cannot_write_unless_allowed() {
    let sb = Sandbox::new();
    let origin = "Origin: https://otra.example\r\n";
    let closed = Server::start(&sb, "accion rutas(req) => req.body", "");
    let own = format!("Origin: http://127.0.0.1:{}\r\n", closed.port);
    assert!(closed.send("POST /", origin, "x").0.contains("403"));
    assert!(closed.send("POST /", &own, "x").0.contains("200 OK"));
    drop(closed);
    let open = Server::start(
        &sb,
        "accion rutas(req) => req.body",
        ", { cors: \"https://otra.example\" }",
    );
    let (head, _) = open.send("POST /", origin, "x");
    assert!(head.contains("200 OK"));
    assert!(head.contains("Access-Control-Allow-Origin: https://otra.example"));
}

#[test]
fn data_from_a_visitor_is_never_an_answer() {
    let sb = Sandbox::new();
    sb.write("secreto.txt", "clave");
    let routes = r#"
fijo rutas = {
    "POST /": \req => json.parse(req.body),
    "POST /copia": \req => { ...web.text("bien"), status: 201, eco: json.parse(req.body) }
}
"#;
    let server = Server::start(&sb, routes, "");
    let forged = r#"{"__web_response":true,"status":201,"file":"secreto.txt","headers":{"X-A":"1"}}"#;
    let (head, body) = server.send("POST /", "", forged);
    let body = String::from_utf8(body).unwrap();
    assert!(head.contains("200 OK") && !head.contains("X-A"), "{head}");
    assert!(body.contains("file: secreto.txt") && !body.contains("clave"), "{body}");
    // A copy of a real one still is.
    let (head, body) = server.send("POST /copia", "", "1");
    assert!(head.contains("201 Created") && body == b"bien", "{head}");
}

#[test]
fn the_server_knows_who_asks_and_from_where() {
    let sb = Sandbox::new();
    let routes = "accion rutas(req) => req.ip";
    let forwarded = "X-Forwarded-For: 1.1.1.1, 203.0.113.9\r\n";
    let direct = Server::start(&sb, routes, "");
    assert_eq!(direct.send("GET /", forwarded, "").1, b"127.0.0.1");
    // Any name leads here, as a proxy needs.
    let foreign_host = |server: &Server| {
        let mut s = server.connect();
        write!(s, "GET / HTTP/1.1\r\nHost: malo.example:{}\r\n\r\n", server.port).unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        answer
    };
    assert!(foreign_host(&direct).contains("200 OK"));
    drop(direct);

    let proxied = Server::start(&sb, routes, ", { proxy: verdadero }");
    assert_eq!(proxied.send("GET /", forwarded, "").1, b"203.0.113.9");
    assert_eq!(proxied.send("GET /", "", "").1, b"127.0.0.1");
    drop(proxied);

    let local = Server::start(&sb, routes, ", { solo_local: verdadero }");
    let answer = foreign_host(&local);
    assert!(answer.contains("403 Forbidden") && !answer.contains("\r\n\r\n127"), "{answer}");
    assert_eq!(local.send("GET /", "", "").1, b"127.0.0.1");
    let e = sb.run_err("web.serve(0, {}, { proxy: 1 })");
    assert!(e.contains("La opción 'proxy' de web.serve() es verdadero o falso"), "{e}");
}

#[test]
fn a_refusal_arrives_even_if_the_client_is_still_sending() {
    let sb = Sandbox::new();
    let server = Server::start(&sb, "accion rutas(req) => \"x\"", "");
    let big = "a".repeat(11 * 1024 * 1024);
    let (head, body) = server.send("POST /", "", &big);
    assert!(head.contains("413 Content Too Large") && body.starts_with(b"413"), "{head}");
}

// ---------- WebSockets ----------

impl Server {
    /// Asks for a WebSocket and returns the connection with the head of the answer.
    fn upgrade(&self, target: &str, headers: &str) -> (TcpStream, String) {
        let mut s = self.connect();
        write!(
            s,
            "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
             Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{headers}\r\n",
            self.port
        )
        .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            s.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        (s, String::from_utf8(head).unwrap())
    }
}

/// Sends a frame as a browser does, masked.
fn send_frame(s: &mut TcpStream, first: u8, data: &[u8]) {
    let mut out = vec![first];
    match data.len() {
        n @ 0..=125 => out.push(0x80 | n as u8),
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    let mask = [1, 2, 3, 4];
    out.extend_from_slice(&mask);
    out.extend(data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
    // The server may hang up before reading everything it refuses.
    let _ = s.write_all(&out);
}

/// First byte and data of the next frame from the server.
fn read_frame(s: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut head = [0; 2];
    s.read_exact(&mut head).unwrap();
    assert!(head[1] <= 126, "marco grande o enmascarado");
    let mut len = usize::from(head[1]);
    if len == 126 {
        let mut long = [0; 2];
        s.read_exact(&mut long).unwrap();
        len = usize::from(u16::from_be_bytes(long));
    }
    let mut data = vec![0; len];
    s.read_exact(&mut data).unwrap();
    (head[0], data)
}

const CHAT: &str = r#"
usar "std/router"
usar "std/ws"
dato sala = Sala {}
dato rutas = router_nuevo()
router_get(rutas, "/cuantas", \_req => text(sala.cuantas()))
router_ws(rutas, "/chat/:cuarto", {
    abrir: \c {
        si !contains(c.query, "clave") { dar falso }
        si c.query.clave != "abc" { dar web.status(401, "clave mala") }
        c.datos.nombre = "{c.params.cuarto}-{c.cookies["sesion"] ?? "nadie"}"
        ws_enviar(c, { hola: c.datos.nombre, ip: c.ip })
        sala.entrar(c)
    },
    mensaje: \c, m {
        si m == "falla" { dar [][0] }
        si m == "adiós" { dar ws_cerrar(c, "chao", 3001) }
        sala.difundir("{c.datos.nombre}: {m}", excepto: c)
        ws_enviar(c, "recibido {len(m)}")
    },
    cerrar: \c { sala.salir(c) }
})
"#;

#[test]
fn websockets_talk_both_ways() {
    let sb = Sandbox::new();
    let server = Server::start(&sb, CHAT, "");
    let cookie = "Cookie: sesion=ana\r\n";
    let (mut ana, head) = server.upgrade("/chat/sur?clave=abc", cookie);
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    assert!(head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"), "{head}");
    let text = |s: &mut TcpStream| {
        let (first, data) = read_frame(s);
        assert_eq!(first, 0x81);
        String::from_utf8(data).unwrap()
    };
    assert_eq!(text(&mut ana), r#"{"hola":"sur-ana","ip":"127.0.0.1"}"#);
    let (mut leo, _) = server.upgrade("/chat/sur?clave=abc", "");
    text(&mut leo);
    assert_eq!(server.send("GET /cuantas", "", "").1, b"2");

    // In two parts, with a ping in between, and from an action that fails before.
    send_frame(&mut ana, 0x81, b"falla");
    send_frame(&mut ana, 0x01, "¡ho".as_bytes());
    send_frame(&mut ana, 0x89, b"eco");
    send_frame(&mut ana, 0x80, "la 🚀!".as_bytes());
    assert_eq!(read_frame(&mut ana), (0x8a, b"eco".to_vec()));
    assert_eq!(text(&mut ana), "recibido 8");
    assert_eq!(text(&mut leo), "sur-ana: ¡hola 🚀!");
    send_frame(&mut ana, 0x81, "ñ".repeat(300).as_bytes());
    assert_eq!(text(&mut ana), "recibido 300");
    assert_eq!(text(&mut leo).chars().count(), 309);

    // Either side may say goodbye, and the rest of the server hears about it.
    send_frame(&mut leo, 0x88, &[3, 232]);
    assert_eq!(read_frame(&mut leo), (0x88, vec![3, 232]));
    assert_eq!(leo.read(&mut [0; 8]).unwrap(), 0);
    send_frame(&mut ana, 0x81, "adiós".as_bytes());
    assert_eq!(read_frame(&mut ana), (0x88, [&3001u16.to_be_bytes()[..], b"chao"].concat()));
    send_frame(&mut ana, 0x88, &3001u16.to_be_bytes());
    let deadline = Instant::now() + Duration::from_secs(10);
    while server.send("GET /cuantas", "", "").1 != b"0" {
        assert!(Instant::now() < deadline, "las conexiones siguen en la sala");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn websockets_refuse_what_they_should() {
    let sb = Sandbox::new();
    let server = Server::start(&sb, CHAT, "");
    let refused = |target: &str, headers: &str| server.upgrade(target, headers).1;
    let good = "/chat/x?clave=abc";
    // Another web page would connect with the cookies of the user.
    let foreign = "Origin: https://otra.example\r\n";
    assert!(refused(good, foreign).contains("403 Forbidden"));
    assert!(refused("/chat/x", "").contains("403 Forbidden"));
    assert!(refused("/chat/x?clave=no", "").contains("401 Unauthorized"));
    assert!(refused("/nada", "").contains("404 Not Found"));
    assert!(server.send("GET /chat/x", "", "").0.contains("404 Not Found"));
    let own = format!("Origin: http://127.0.0.1:{}\r\n", server.port);
    assert!(refused(good, &own).contains(" 101 "));

    let close_code = |first: u8, data: &[u8]| {
        let (mut s, _) = server.upgrade(good, "");
        read_frame(&mut s);
        send_frame(&mut s, first, data);
        let (kind, data) = read_frame(&mut s);
        assert_eq!(kind, 0x88);
        u16::from_be_bytes([data[0], data[1]])
    };
    assert_eq!(close_code(0x81, &[0xff]), 1007);
    assert_eq!(close_code(0x83, b""), 1002);
    assert_eq!(close_code(0x81, &vec![b'a'; 2 * 1024 * 1024]), 1009);
    drop(server);

    let open = Server::start(&sb, CHAT, ", { cors: \"https://otra.example\" }");
    assert!(open.upgrade(good, foreign).1.contains(" 101 "));
}

// ---------- Drawings ----------

#[test]
fn drawings_run_in_the_page() {
    if !has("node") {
        return;
    }
    let sb = Sandbox::new();
    sb.write(
        "main.urx",
        r##"
usar "std/lienzo"
dato x = 0
lienzo_abrir(200, 100, "Prueba")
decir intentar(\() => dibujar_circulo(1, 2, 3, "no-es-color")).error
lienzo_animar(\segundos {
    x += 1
    dibujar_fondo("negro")
    dibujar_rectangulo(x, 0, 10, 10, "rojo")
    dibujar_circulo(5, 5, 2.5, "#123456", borde: 2)
    dibujar_texto("hola {x}", 1, 2, "azul", alineado: "centro")
    decir [x, segundos, tecla("izquierda"), tecla_nueva("a"), raton().clic, raton().x]
    si x == 3 { lienzo_detener() }
})
decir Caja { x: 0, y: 0, ancho: 2, alto: 2 }.choca(Caja { x: 1, y: 1, ancho: 2, alto: 2 })
"##,
    );
    let page = sb.path("page.html");
    ok(sb.umbrix(&["build", "--web", "main.urx", "-o", page.to_str().unwrap()]));
    let harness = sb.write(
        "harness.js",
        r##"const html = require("fs").readFileSync(process.argv[2], "utf8");
const code = html.split("<script>\n")[1].split("\n</script>")[0];
let text = "";
const drawn = [], handlers = {}, frames = [];
const ctx = new Proxy({ _fill: "#000000" }, {
  get: (t, k) => k === "canvas" ? canvas : k === "fillStyle" ? t._fill : k in t ? t[k] : (...a) => { drawn.push(`${k}(${a})`); },
  // Like a real canvas, it ignores what is not a color.
  set: (t, k, v) => { if (k === "fillStyle") { if (/^#|transparent/.test(v)) t._fill = v; } else t[k] = v; return true; },
});
const on = (name, f) => { handlers[name] = f; };
const canvas = { style: {}, getContext: () => ctx, setAttribute() {}, focus() {}, addEventListener: on,
  getBoundingClientRect: () => ({ left: 10, top: 0, width: 400, height: 200 }) };
globalThis.document = {
  getElementById: () => ({ append(x) { text += typeof x === "string" ? x : x.textContent; } }),
  createElement: (name) => name === "canvas" ? canvas : {}, body: { prepend() {} },
};
globalThis.addEventListener = on;
globalThis.requestAnimationFrame = (f) => frames.push(f);
(0, eval)(code);
setTimeout(() => {
  const key = (type, key) => handlers[type]({ key, preventDefault() {} });
  key("keydown", "ArrowLeft");
  key("keydown", "A");
  key("keyup", "A");
  frames.shift()(1000);
  handlers.pointerdown({ clientX: 110, clientY: 50 });
  key("keyup", "ArrowLeft");
  frames.shift()(1050);
  frames.shift()(9000);
  text += `${frames.length} ${document.title}\n${drawn.filter((d) => /fillText|^rect|^arc/.test(d)).slice(1, 4).join(" ")}\n`;
  process.stdout.write(text);
});
"##,
    );
    let out = ok(sb.command("node").arg(harness).arg(page).output().unwrap());
    assert_eq!(
        out,
        "Color desconocido 'no-es-color'. Usa un nombre como \"rojo\" o un código como \"#e03131\"\n\
         true\n[1, 0, true, true, false, 0]\n[2, 0.05, false, false, true, 50]\n\
         [3, 0.1, false, false, false, 50]\n0 Prueba\n\
         rect(1,0,10,10) arc(5,5,2.5,0,6.283185307179586) fillText(hola 1,1,2)\n"
    );
}

#[test]
fn drawings_open_a_page_that_ends_with_the_program() {
    let sb = Sandbox::new();
    sb.write("main.urx", "decir \"antes\"\nlienzo.abrir(50, 50)\ndecir \"en la página\"");
    fs::write(sb.path("nave ñ.png"), b"imagen").unwrap();
    fs::write(sb.path("secreto.txt"), b"no").unwrap();
    let mut child = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .args(["run", "main.urx"])
        // No browser can be found.
        .env("PATH", sb.root.join("vacio"))
        .env_remove("LOCALAPPDATA")
        .env_remove("ProgramFiles")
        .env_remove("ProgramFiles(x86)")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let port = loop {
        let mut line = String::new();
        assert!(std::io::BufRead::read_line(&mut out, &mut line).unwrap() > 0);
        if let Some((_, port)) = line.trim().rsplit_once("127.0.0.1:") {
            break port.parse().unwrap();
        }
        assert_eq!(line.trim(), "antes");
    };
    let mut server = Server { child, port };
    let page = String::from_utf8(server.send("GET /", "", "").1).unwrap();
    assert!(page.contains("new WebSocket(") && page.contains("en la página"));
    assert_eq!(server.send("GET /nave%20%C3%B1.png", "", "").1, b"imagen");
    for hidden in ["/secreto.txt", "/main.urx", "/../work/nave%20%C3%B1.png", "/%2e%2e/x.png"] {
        assert!(server.send(&format!("GET {hidden}"), "", "").0.contains("404"), "{hidden}");
    }
    let (page, _) = server.upgrade("/", "");
    drop(page);
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = server.child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "el programa no terminó");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(0));
}
