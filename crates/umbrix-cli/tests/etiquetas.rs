//! Texts with a tag, `html"<p>{x}</p>"`: the errors, the formatter and the editor.

mod sandbox;

use sandbox::*;

const TAG: &str = "accion ver(partes: [text], valores: [any]) -> text => \"{partes} {valores}\"\n";

#[test]
fn both_compilers_explain_the_mistakes_the_same_way() {
    let sb = Sandbox::new();
    let compiler = repo().join("compiler/main.urx");
    for code in [
        "decir 3 |> ver\"a{1}\"",
        "decir [3 |> ver\"\"]",
        "decir ver \"a\"",
        "decir ver\"a\"\"b\"",
        "decir ver\"a{1 +}\"",
        "decir ver\"a{x:zz}\"",
        "decir ver\"sin cerrar",
        "decir ver'a'",
        "decir ver(1)\"a\"",
        "decir \"{ver \"a\"}\"",
    ] {
        sb.write("main.urx", &format!("{TAG}{code}"));
        let expected = err(sb.umbrix(&["build", "--node", "main.urx"]));
        let out = sb.umbrix(&["run", compiler.to_str().unwrap(), "main.urx"]);
        assert_eq!(out.status.code(), Some(1), "{code}");
        assert_eq!(lines(&out.stdout), expected, "{code}");
    }
}

#[test]
fn the_checker_says_what_is_wrong_with_a_tag() {
    let sb = Sandbox::new();
    let fails = |code: &str| sb.run_err(&format!("{TAG}{code}"));

    let out = fails("accion total(partes: [text], valores: [int]) -> int => sum(valores)\ndecir total\"a {3} b {\"uno\"}\"");
    assert!(out.contains("'total' espera valores de tipo 'int', y este es 'text'"), "{out}");
    // It points at the value, not at the whole text.
    assert!(out.contains("main.urx:3:22"), "{out}");

    let out = fails("accion saludo(n: text) => n\ndecir saludo\"Ana\"");
    assert!(out.contains("'saludo' no sirve como etiqueta"), "{out}");
    assert!(out.contains("accion mia(partes: [text], valores: [any])"), "{out}");

    assert!(fails("decir nada\"a\"").contains("no definido 'nada'"));
    assert!(fails("fijo n = 3\ndecir n\"a\"").contains("No se puede invocar"));
    // A type is not a tag, and the text may be anywhere in an expression.
    fails("estructura T { x: int }\ndecir T\"a\"");
    fails("fijo x: int = ver\"a\"");
}

#[test]
fn the_formatter_never_separates_the_tag() {
    let sb = Sandbox::new();
    let code = format!("{TAG}decir   ver\"a{{ 1+2 }}\"\ndecir\"b\"\nfijo m={{t:ver}}\ndecir m.t\"c\"\n");
    sb.write("main.urx", &code);
    let before = ok(sb.umbrix(&["run", "main.urx"]));
    ok(sb.umbrix(&["fmt", "main.urx"]));
    let after = sb.read("main.urx");
    assert!(after.contains("decir ver\"a"), "{after}");
    assert!(after.contains("decir \"b\""), "{after}");
    assert!(after.contains("decir m.t\"c\""), "{after}");
    assert_eq!(ok(sb.umbrix(&["run", "main.urx"])), before);
    ok(sb.umbrix(&["fmt", "--revisar", "main.urx"]));
}
