//! `--json`: the errors as data.

mod sandbox;

use sandbox::*;
use umbrix_ast::Span;
use umbrix_eval::{stdlib, Value};

fn at(value: &Value, path: &str) -> Value {
    path.split('.').fold(value.clone(), |v, key| match &v {
        Value::Map(m) => m.borrow().get(key).cloned().unwrap_or(Value::Void),
        Value::List(l) => l.borrow().get(key.parse::<usize>().unwrap()).cloned().unwrap_or(Value::Void),
        _ => Value::Void,
    })
}

fn show(value: &Value, path: &str) -> String {
    at(value, path).to_string()
}

fn read(line: &str) -> Value {
    let value = stdlib::parse_json(line.trim(), Span::default()).unwrap_or_else(|_| panic!("{line}"));
    assert_eq!(show(&value, "esquema"), "1");
    value
}

fn items(value: &Value, path: &str) -> Vec<Value> {
    match at(value, path) {
        Value::List(l) => l.borrow().clone(),
        other => panic!("{path}: {other}"),
    }
}

/// Applies the first fix of each error, from the last one to the first.
fn corrected(code: &str, answer: &Value) -> String {
    let mut letters: Vec<Vec<char>> = code.split('\n').map(|l| l.chars().collect()).collect();
    let mut errors = items(answer, "errores");
    let number = |v: &Value, key| show(v, key).parse::<usize>().unwrap();
    errors.sort_by_key(|e| std::cmp::Reverse((number(e, "linea"), number(e, "columna"))));
    for error in errors {
        let Value::Map(_) = at(&error, "arreglos.0.cambios.0") else {
            continue;
        };
        for change in items(&error, "arreglos.0.cambios") {
            let line = number(&change, "linea");
            assert_eq!(line, number(&change, "fin_linea"));
            let range = number(&change, "columna") - 1..number(&change, "fin_columna") - 1;
            letters[line - 1].splice(range, show(&change, "texto").chars());
        }
    }
    let lines: Vec<String> = letters.iter().map(|l| l.iter().collect()).collect();
    lines.join("\n")
}

#[test]
fn a_program_with_foreign_habits_is_corrected_only_with_its_fixes() {
    let sb = Sandbox::new();
    let mut code = [
        "// saludos",
        "function saludar(nombre) {",
        "    return f\"¡Hola, {nombre}!\"",
        "}",
        "const años = [1, 2, 3]",
        "años.push(4)",
        "for (const año of años) {",
        "    if año === 2 { console.log(\"🚀 dos\", año) } else if año > 3 {",
        "        println(saludar(\"Ñandú\"))",
        "    }",
        "}",
        "decir años[1:2]",
        "decir años.length",
    ]
    .join("\n");
    // Reading and types are checked one after the other, so it takes some rounds.
    for _ in 0..8 {
        sb.write("main.urx", &code);
        let out = sb.umbrix(&["check", "main.urx", "--json"]);
        let answer = read(&lines(&out.stdout));
        if out.status.success() {
            assert_eq!(show(&answer, "ok"), "true");
            let shown = ok(sb.umbrix(&["run", "main.urx"]));
            assert_eq!(shown, "🚀 dos 2\n¡Hola, Ñandú!\n[2]\n4\n", "{code}");
            return;
        }
        let next = corrected(&code, &answer);
        assert_ne!(next, code, "sin arreglos: {answer}");
        code = next;
    }
    panic!("no se corrigió:\n{code}");
}

#[test]
fn errors_say_where_they_are_even_in_other_files() {
    let sb = Sandbox::new();
    sb.write("src/util.urx", "accion doble(n: int) -> int {\n    dar n * nn\n}");
    sb.write("src/main.urx", "usar \"util\"\ndecir doble(2)");
    let out = sb.umbrix(&["check", "src/main.urx", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let answer = read(&lines(&out.stdout));
    let error = at(&answer, "errores.0");
    assert_eq!(show(&error, "archivo"), "src/util.urx");
    let place = ["linea", "columna", "fin_linea", "fin_columna"].map(|k| show(&error, k));
    assert_eq!(place, ["2", "13", "2", "15"]);
    assert_eq!((show(&error, "codigo"), show(&error, "gravedad")), ("U0301".into(), "error".into()));

    let out = sb.umbrix(&["check", "no_existe.urx", "--json"]);
    let answer = read(&lines(&out.stdout));
    assert!(show(&answer, "errores.0.mensaje").contains("No se pudo leer"));
    let out = sb.umbrix(&["lint", "--json", "src/util.urx"]);
    assert_eq!(out.status.code(), Some(1));
    sb.write("aviso.urx", "accion f() {\n    fijo sobra = 1\n}\nf()");
    let answer = read(&lines(&sb.umbrix(&["lint", "aviso.urx", "--json"]).stdout));
    assert_eq!(show(&answer, "errores.0.gravedad"), "aviso");
    assert_eq!(show(&answer, "errores.0.arreglos.0.cambios.0.texto"), "_sobra");
}

#[test]
fn running_tells_the_error_at_the_end_of_the_other_output() {
    let sb = Sandbox::new();
    sb.write(
        "main.urx",
        "decir os.args()\naccion mitad(a: int, b: int) -> int => a / b\ndecir mitad(1, 0)",
    );
    let out = sb.umbrix(&["run", "--json", "main.urx", "--json", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(lines(&out.stdout), "[--json, x]\n");
    let answer = read(lines(&out.stderr).lines().last().unwrap());
    assert_eq!(show(&answer, "errores.0.codigo"), "U0802");
    assert_eq!(show(&answer, "errores.0.llamadas.0.accion"), "mitad");
    assert_eq!(show(&answer, "errores.0.llamadas.0.linea"), "3");
    sb.write("main.urx", "decir 1");
    let answer = read(&lines(&sb.umbrix(&["run", "--json", "main.urx"]).stderr));
    assert_eq!(show(&answer, "ok"), "true");
    // An unknown option is not a file.
    assert!(err(sb.umbrix(&["run", "--jsno", "main.urx"])).contains("Opción desconocida"));
}

#[test]
fn tests_and_format_answer_too() {
    let sb = Sandbox::new();
    sb.write("tests/a.urx", "usar \"std/test\"\ntest_igual(\"ñ\", 1, 2)\ntest_resumen()");
    sb.write("tests/b.urx", "decir 1");
    sb.write("tests/c.urx", "decir nada");
    let out = sb.umbrix(&["test", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let answer = read(&lines(&out.stdout));
    assert_eq!((show(&answer, "correctos"), show(&answer, "fallas")), ("1".into(), "2".into()));
    assert_eq!(show(&answer, "archivos.0.archivo"), "tests/a.urx");
    assert!(show(&answer, "archivos.0.detalle.0").contains("[FAIL] ñ"));
    assert_eq!(show(&answer, "archivos.2.errores.0.codigo"), "U0301");
    let answer = read(&lines(&sb.umbrix(&["test", "vacia", "--json"]).stdout));
    assert_eq!(show(&answer, "ok"), "false");

    sb.write("feo.urx", "fijo a = 1\ndecir   a");
    let out = sb.umbrix(&["fmt", "feo.urx", "--revisar", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let answer = read(&lines(&out.stdout));
    assert_eq!(show(&answer, "por_formatear.0.primera_linea"), "2");
    ok(sb.umbrix(&["fmt", "feo.urx"]));
    ok(sb.umbrix(&["fmt", "feo.urx", "--revisar", "--json"]));
}
