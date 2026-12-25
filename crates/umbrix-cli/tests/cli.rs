//! End-to-end tests: they run the real `umbrix` binary the way a user would.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Temporary folder outside the repository, with the standard library installed in its
/// own home (`HOME/.umbrix/std`) like after running the installer.
struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "umbrix_test_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let std_dir = root.join("home/.umbrix/std");
        fs::create_dir_all(&std_dir).unwrap();
        fs::create_dir_all(root.join("work")).unwrap();
        for entry in fs::read_dir(repo().join("std")).unwrap() {
            let path = entry.unwrap().path();
            fs::copy(&path, std_dir.join(path.file_name().unwrap())).unwrap();
        }
        Self { root }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join("work").join(rel)
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn command(&self, program: impl AsRef<Path>) -> Command {
        let mut cmd = Command::new(program.as_ref());
        cmd.current_dir(self.root.join("work"))
            .env("HOME", self.root.join("home"))
            .env("USERPROFILE", self.root.join("home"))
            // rustc is a rustup proxy that looks for its toolchain in the real home.
            .env("RUSTUP_HOME", rustup_home())
            .env("UMBRIX_NO_UPDATE_CHECK", "1");
        cmd
    }

    fn umbrix(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_umbrix"))
            .args(args)
            .output()
            .unwrap()
    }

    /// Runs `code` and returns its output, failing the test if the program fails.
    fn run(&self, code: &str) -> String {
        self.write("main.urx", code);
        ok(self.umbrix(&["run", "main.urx"]))
    }

    /// Runs `code`, which must fail, and returns what it printed as error.
    fn run_err(&self, code: &str) -> String {
        self.write("main.urx", code);
        err(self.umbrix(&["run", "main.urx"]))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn rustup_home() -> PathBuf {
    std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
            PathBuf::from(home.unwrap_or_default()).join(".rustup")
        })
}

fn lines(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "salida: {}\nerror: {}",
        lines(&out.stdout),
        lines(&out.stderr)
    );
    lines(&out.stdout)
}

fn err(out: Output) -> String {
    // A controlled failure, not a crash of the runtime.
    assert_eq!(out.status.code(), Some(1), "error: {}", lines(&out.stderr));
    lines(&out.stderr)
}

fn has(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

// ---------- The three engines agree ----------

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
    let sb = Sandbox::new();
    let program = repo().join("tests/programas/lenguaje.urx");
    let program = program.to_str().unwrap();
    let expected = ok(sb.umbrix(&["run", program]));
    assert!(expected.contains("recursión detenida"));
    if has("node") {
        assert_eq!(web_output(&sb, program), expected);
    }
}

#[test]
fn interpreter_vm_and_web_agree_on_the_vm_subset() {
    let sb = Sandbox::new();
    let program = repo().join("tests/programas/vm.urx");
    let program = program.to_str().unwrap();
    let expected = ok(sb.umbrix(&["run", program]));
    assert_eq!(ok(sb.umbrix(&["vm", program])), expected);
    if has("node") {
        assert_eq!(web_output(&sb, program), expected);
    }
}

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
    assert!(count >= 48);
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
    let out = sb.run("fijo m = 0 - 9223372036854775807 - 1\ndecir \"{m / -1} {m % -1} {-m}\"");
    assert_eq!(out, "-9223372036854775808 0 -9223372036854775808\n");
    let deep = format!("decir json.parse(\"{}\") ?? \"no\"", "[".repeat(100_000));
    assert_eq!(sb.run(&deep), "no\n");
    let nested = format!("decir {}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(sb.run_err(&nested).contains("demasiado anidado"));
    let e = sb.run_err("decir len(0..9000000000000000000)");
    assert!(e.contains("demasiado grande"), "{e}");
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
fn native_build_supports_text_match_and_refuses_what_it_cannot_compile() {
    let sb = Sandbox::new();
    sb.write("main.urx", "fijo r = int(\"x\") or 3\ndecir r");
    let e = err(sb.umbrix(&["build", "main.urx", "-o", "x.exe"]));
    assert!(e.contains("rescate de errores"), "{e}");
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
        let child = sb
            .command(env!("CARGO_BIN_EXE_umbrix"))
            .args(["run", "server.urx"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let server = Self { child, port };
        let deadline = Instant::now() + Duration::from_secs(20);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < deadline, "el servidor no arrancó");
            std::thread::sleep(Duration::from_millis(30));
        }
        server
    }

    fn connect(&self) -> TcpStream {
        let s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s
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

    assert!(server.send("GET /ir", "", "").0.contains("303 See Other"));
    assert!(server.send("GET /error", "", "").0.contains("500 Internal"));
    assert!(server.send("GET /nada", "", "").0.contains("404 Not Found"));
    let (_, body) = server.send("POST /eco", "", "añ");
    assert_eq!(body, "añ".as_bytes());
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

// ---------- VS Code extension ----------

/// Catalogue used by the extension to complete names, taken from the real sources.
fn completions() -> String {
    use umbrix_ast::{natives, Param, StmtKind};
    let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let entry = |name: &str, detail: &str| format!("[{}, {}]", quote(name), quote(detail));
    let section = |title: &str, items: Vec<String>| {
        format!("  {}: [\n    {}\n  ]", quote(title), items.join(",\n    "))
    };

    let mut globals = Vec::new();
    for n in natives::NATIVES.iter().filter(|n| n.module.is_empty()) {
        for name in n.aliases.iter().chain([&n.name]) {
            globals.push(entry(name, n.signature()));
        }
    }
    let mut out = vec![section("", globals)];
    for module in natives::module_names() {
        let members = natives::NATIVES
            .iter()
            .filter(|n| n.module == module)
            .map(|n| entry(n.name, n.signature()))
            .collect();
        out.push(section(module, members));
    }

    let mut files: Vec<PathBuf> = fs::read_dir(repo().join("std"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let program = umbrix_parser::Parser::parse(umbrix_lexer::Lexer::tokenize(&text).unwrap());
        let mut acts = Vec::new();
        for stmt in program.unwrap().stmts {
            if let StmtKind::ActDecl {
                name,
                params,
                return_type,
                ..
            } = stmt.kind
            {
                if name.starts_with("__") {
                    continue;
                }
                let show = |p: &Param| {
                    let ty = p.ty.as_ref().map(|t| format!(": {t}")).unwrap_or_default();
                    let optional = if p.default.is_some() { "?" } else { "" };
                    format!("{}{optional}{ty}", p.name)
                };
                let params: Vec<String> = params.iter().map(show).collect();
                let ret = return_type.map(|t| format!(" -> {t}")).unwrap_or_default();
                acts.push(entry(&name, &format!("({}){ret}", params.join(", "))));
            }
        }
        let module = file.file_stem().unwrap().to_str().unwrap();
        out.push(section(&format!("std/{module}"), acts));
    }
    format!("{{\n{}\n}}\n", out.join(",\n"))
}

#[test]
fn vscode_completions_are_up_to_date() {
    let path = repo().join("editors/vscode-umbrix/completions.json");
    let expected = completions();
    if std::env::var_os("UMBRIX_ACTUALIZAR").is_some() {
        fs::write(&path, &expected).unwrap();
    }
    let actual = lines(&fs::read(&path).unwrap_or_default());
    assert!(
        actual == expected,
        "completions.json está desactualizado. Regenéralo con:\n  UMBRIX_ACTUALIZAR=1 cargo test -p umbrix-cli vscode"
    );
}
