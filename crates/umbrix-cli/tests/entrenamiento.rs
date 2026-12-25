//! Tensors, neural networks and the examples that train models, from the command line.

use std::fs;

mod sandbox;
use sandbox::*;

/// Runs an example of examples/entrenamiento from another folder, with the given files next
/// to it, as a person would.
fn example(sb: &Sandbox, name: &str, files: &[&str], args: &[&str]) -> String {
    let folder = repo().join("examples").join("entrenamiento");
    for file in files {
        fs::copy(folder.join(file), sb.path(file)).unwrap();
    }
    let program = folder.join(name);
    let mut all = vec!["run", program.to_str().unwrap()];
    all.extend(args);
    ok(sb.umbrix(&all))
}

#[test]
fn the_digits_example_learns_saves_and_reports() {
    let sb = Sandbox::new();
    let out = example(&sb, "digitos.urx", &[], &[]);
    assert!(out.contains("Época 8/8") || out.contains("se detiene aquí"), "{out}");
    let accuracy: f64 = out
        .lines()
        .find_map(|l| l.strip_prefix("Acertó ")?.strip_suffix('%')?.parse().ok())
        .expect(&out);
    assert!(accuracy > 90.0, "{out}");
    assert!(out.contains("lee el dibujo de arriba como un 7"), "{out}");
    let model = fs::read(sb.path("resultado_digitos").join("digitos.safetensors")).unwrap();
    assert_eq!(model[8], b'{');
    let page = sb.read("resultado_digitos/informe.html");
    assert!(page.contains("<svg") && page.contains("En qué se confunde"));
    assert!(!page.contains("<script"), "the report is only a drawing");
}

#[test]
fn the_prices_example_compares_models() {
    let sb = Sandbox::new();
    let out = example(&sb, "precios.urx", &["casas.csv"], &[]);
    for text in ["320 casas", "Lineal", "Refuerzo", "Gana '", "R²", "valdría unos"] {
        assert!(out.contains(text), "falta {text}:\n{out}");
    }
    assert!(sb.path("resultado_precios").join("precios.safetensors").exists());
}

#[test]
fn the_writer_example_learns_from_any_text() {
    let sb = Sandbox::new();
    let text = "El sol sale por el este.\nLa luna sale de noche.\nEl que mucho duerme, poco ve.\n";
    sb.write("mi texto ñ.txt", &text.repeat(4));
    let out = example(&sb, "escritor.urx", &[], &["mi texto ñ.txt"]);
    assert!(out.contains("Época 14/14"), "{out}");
    assert!(out.contains("  - El que"), "{out}");
    let saved = sb.path("resultado_escritor");
    assert!(saved.join("escritor.safetensors").exists() && saved.join("piezas.json").exists());
}

#[test]
fn the_checker_knows_tensors() {
    let sb = Sandbox::new();
    let error = |code: &str| {
        sb.write("main.urx", code);
        lines(&sb.umbrix(&["check", "main.urx"]).stderr)
    };
    let good = "accion f(x: tensor) -> tensor => (x * 2 - 1).softmax()\n\
                fijo x = tensor.crear([1, 2])\n\
                decir f(x).suma(0)\nbucle i, v en x { decir v }\n";
    assert_eq!(error(good), "");
    for (code, message) in [
        ("fijo x = tensor.ceros([2])\ndecir x.sume()", "¿Quisiste decir 'suma'?"),
        ("fijo x = tensor.ceros([2])\ndecir x + [1, 2]", "tensor.crear(lista)"),
        ("fijo x = tensor.ceros([2])\nsi x > 1 { decir 1 }", "tensor.mayor(a, b)"),
        ("fijo x = tensor.ceros([2])\nx[0] = 1", "no se pueden cambiar uno por uno"),
        ("accion f(x: tensor) => x\nf([1, 2])", "tensor"),
        ("decir tensor.ceros()", "argumento"),
    ] {
        let found = error(code);
        assert!(found.contains(message), "{code}\n{found}");
    }
}

/// A program compiled for a page or for Node says that it cannot, instead of failing oddly.
#[test]
fn tensors_are_only_for_the_interpreter() {
    let sb = Sandbox::new();
    let code = "intentar { decir tensor.ceros([2]) } si_falla motivo { decir motivo }\n";
    let file = sb.write("main.urx", code);
    let file = file.to_str().unwrap();
    for target in ["--web", "--node"] {
        let out = sb.umbrix(&["build", target, file]);
        assert!(out.status.success());
        assert!(lines(&out.stderr).contains("tensor.ceros"), "{}", lines(&out.stderr));
    }
    if has("node") {
        ok(sb.umbrix(&["build", "--node", file, "-o", "programa.js"]));
        let out = ok(sb.command("node").arg("programa.js").output().unwrap());
        assert!(out.contains("no está disponible"), "{out}");
    }
}

/// A confined program can train, but its models only go where it may write, and asking for
/// too much memory is an error it can attend.
#[test]
fn models_respect_the_permissions() {
    let sb = Sandbox::new();
    fs::create_dir_all(sb.path("dentro")).unwrap();
    sb.write(
        "main.urx",
        r#"usar "std/red"
usar "std/aprender"
accion probar(tarea: any) { decir intentar(tarea).error }
fijo red = red_secuencial([capa_densa(2, 2)])
red.entrenar([[0, 1], [1, 0]], [0, 1], { mostrar: falso })
fijo arbol = modelo_arbol().entrenar([[0], [1]], ["a", "b"])
red.guardar("dentro/red.safetensors")
modelo_guardar(arbol, "dentro/arbol.safetensors")
decir modelo_cargar("dentro/arbol.safetensors").predecir([[1]])
probar(\() => red.guardar("fuera.safetensors"))
probar(\() => modelo_guardar(arbol, "dentro/../fuera.safetensors"))
probar(\() => red_cargar("fuera.safetensors"))
probar(\ {
    tensor.memoria(1_000_000)
    dar tensor.ceros([100_000_000])
})
"#,
    );
    let flags = ["--aislado", "--permitir=leer:dentro", "--permitir=escribir:dentro", "--memoria=300MB"];
    let out = ok(sb.umbrix(&[&["run"], &flags[..], &["main.urx"]].concat()));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 5, "{out}");
    assert_eq!(lines[0], "[b]");
    assert!(lines[1..4].iter().all(|l| l.contains("está aislado y no puede")), "{out}");
    assert!(lines[4].contains("No hay memoria"), "{out}");
    assert!(!sb.path("fuera.safetensors").exists());
}
