//! `umbrix build`: a compiled program must do exactly what `umbrix run` does.

mod sandbox;

use sandbox::{err, has, lines, ok, repo, Sandbox};
use std::fs;

/// Runs the same code both ways and compares everything that can be seen.
fn compare(sb: &Sandbox, code: &str) {
    let exe = sb.native(code);
    let expected = sb.umbrix(&["run", "main.urx"]);
    let got = sb.command(&exe).output().unwrap();
    assert_eq!(lines(&got.stdout), lines(&expected.stdout), "{code}");
    assert_eq!(lines(&got.stderr), lines(&expected.stderr), "{code}");
    assert_eq!(got.status.code(), expected.status.code(), "{code}");
}

#[test]
fn what_cannot_be_translated_carries_the_engine() {
    let sb = Sandbox::new();
    sb.write("main.urx", "si falso { lienzo.limpiar(\"red\") }\ndecir 3");
    let exe = sb.path("x.exe");
    let out = ok(sb.umbrix(&["build", "main.urx", "-o", exe.to_str().unwrap()]));
    assert!(out.contains("App empaquetada"), "{out}");
    assert_eq!(ok(sb.command(&exe).output().unwrap()), "3\n");
}

/// Only the engine enforces them.
#[test]
fn a_project_with_permissions_carries_the_engine() {
    let sb = Sandbox::new();
    sb.write("umbrix.toml", "[permisos]\nleer = [\"datos\"]\n");
    sb.write("secreto.txt", "no");
    sb.write("main.urx", "decir fs.read(\"secreto.txt\")");
    let exe = sb.path("x.exe");
    let out = ok(sb.umbrix(&["build", "main.urx", "-o", exe.to_str().unwrap()]));
    assert!(out.contains("[permisos]"), "{out}");
    assert!(err(sb.command(&exe).output().unwrap()).contains("aislado"));
}

#[test]
fn without_rust_it_also_makes_a_program() {
    let sb = Sandbox::new();
    sb.write("main.urx", "decir 7");
    let exe = sb.path("x.exe");
    let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
    let out = cmd
        .env("PATH", sb.root.join("vacio"))
        .args(["build", "main.urx", "-o", exe.to_str().unwrap()])
        .output()
        .unwrap();
    let out = ok(out);
    assert!(out.contains("rustup.rs"), "{out}");
    assert_eq!(ok(sb.command(&exe).output().unwrap()), "7\n");
}

#[test]
fn the_programs_of_the_language_give_the_same() {
    if !has("rustc") {
        return;
    }
    let sb = Sandbox::new();
    for entry in fs::read_dir(repo().join("tests/programas")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "urx") {
            compare(&sb, &fs::read_to_string(path).unwrap());
        }
    }
}

#[test]
fn errors_are_the_same_and_never_a_wrong_number() {
    if !has("rustc") {
        return;
    }
    let sb = Sandbox::new();
    for (code, message) in [
        ("accion f(a: int, b: int) -> int => a / b\ndecir f(1, 0)", "División por cero"),
        ("dato x = 9223372036854775807\nx += 1\ndecir x", "no cabe en un 'int'"),
        ("fijo xs = [1]\ndato i = 3\ni += 1\ndecir xs[i]", "Índice 4 fuera de rango"),
        ("fijo cero = 0.0\ndecir 1.0 / cero", "División por cero"),
        ("fijo cero = 0.0\ndecir 5.5 % cero", "Módulo por cero"),
        ("accion f(n: int) -> int => 1 + f(n + 1)\ndecir f(0)", "Recursión demasiado profunda"),
        ("fijo m = { a: 1 }\nfijo k = \"ñ\"\ndecir m[k]", "Clave 'ñ' no encontrada"),
        ("accion a(x) => x.campo\naccion b(x) { dar a(x) }\nb(nulo)", "No se puede leer el campo"),
    ] {
        let e = err(sb.command(sb.native(code)).output().unwrap());
        assert!(e.contains(message), "{code}: {e}");
        assert!(!e.contains("panicked"), "{e}");
        // The depth where a recursion stops depends on the size of each call.
        if !message.contains("profunda") {
            assert_eq!(e, sb.run_err(code));
        }
    }
}

/// Each one of these gave something else at some point, or could.
#[test]
fn shared_values_defaults_and_wrong_types() {
    if !has("rustc") {
        return;
    }
    let sb = Sandbox::new();
    for code in [
        "accion poner(xs: [int]) {\n    dato ys = xs\n    ys[0] = 9\n}\ndato l = [1, 2]\nponer(l)\ndecir l[0]",
        "estructura P { x: int }\naccion misma(p: P) -> P { dar p }\ndato p = P { x: 1 }\ndato q = misma(p)\nq.x = 5\ndecir p.x",
        "accion f(a: int, b: int = a * 2) -> int => a + b\nfijo a = 100\ndecir f(1)",
        "fijo base = 10\naccion f(x: int = base) -> int => x\naccion g() -> int {\n    fijo base = 1\n    dar f() + base\n}\ndecir g()",
        // The annotations are not a promise: `any` goes anywhere.
        "accion f(x) -> int { dar x }\naccion g(x) { dar x }\nfijo n: int = f(\"hola\")\ndecir n\nfijo xs: [int] = [1]\npush(g(xs), \"t\")\ndecir xs\ndecir xs[1]",
        "accion f(x) { dar x }\nestructura P { n: int }\nfijo p = P { n: 1 }\nfijo q = f(p)\nq.n = \"texto\"\ndecir p\ndecir p.n",
        "fijo d = json.parse(\"[1, 2.5, null]\")\ndato s = 0\nbucle x en d { s = s + (x ?? 0) }\ndecir s",
        // A variable is shared, and each turn of a loop has its own.
        "fijo fs = []\nbucle i en 0..3 {\n    dato n = i\n    push(fs, \\ { n += 10\n        dar n })\n}\nfs[0]()\ndecir map(fs, \\f => f())",
        "dato s = \"a\"\ns += s\ndecir s\nfijo r = s\ns += \"b\"\ndecir [r, s]",
        // A native with the name of something of the program, and the other way round.
        "fijo antes = sum\nsi verdadero {\n    fijo sum = 3\n    decir sum\n}\ndecir antes([1, 2])",
        "fijo f = si 1 < 2 { len } sino { upper }\ndecir f(\"ñandú\")",
        "decir math.round(2.567, 2)\ndecir math.round(2.5)\nfijo r = math.round\ndecir r(2.567, 1)",
        "decir si_nada() ?? \"respaldo\"\naccion si_nada() { fallar(\"no\") }",
        "bucle i en 9223372036854775805..=9223372036854775807 { decir i }",
        "fijo t = paralelo { dar [1, \"dos\", { tres: 3 }] }\ndecir esperar(t)",
        "decir [-7 / 2, -7 % 3, 7 % -3, -9223372036854775807 - 1, 1e300 * 10.0, 0.1 + 0.2]",
        "decir \"{\"🚀ñ\"[1]} {cortar(\"añb\", -2)} {len(\"👩‍👩‍👧\")}\"",
        "accion nada(x) { dar x }\ndecir nada(nulo) ?? 5",
        "",
    ] {
        compare(&sb, code);
    }
}

#[test]
fn modules_arguments_and_folders_with_spaces() {
    if !has("rustc") {
        return;
    }
    let sb = Sandbox::new();
    sb.write("mi módulo.urx", "accion saludo(n: text) -> text { dar \"¡Hola {n}!\" }\naccion romper() { fallar(\"roto\") }");
    let code = "usar \"mi módulo\"\ndecir saludo(os.args()[0])\nromper()";
    let exe = sb.native(code);
    let moved = sb.path("otra carpeta/mi programa.exe");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::rename(exe, &moved).unwrap();
    fs::remove_file(sb.path("mi módulo.urx")).unwrap();
    let out = sb.command(&moved).arg("Ana María").output().unwrap();
    assert_eq!(lines(&out.stdout), "¡Hola Ana María!\n");
    let e = err(out);
    assert!(e.contains("roto") && e.contains("mi módulo.urx:2"), "{e}");
    // Where the program was made is nobody's business.
    let made = fs::read(&moved).unwrap();
    let folder = sb.root.to_string_lossy().into_owned();
    assert!(!made.windows(folder.len()).any(|w| w == folder.as_bytes()));
}
