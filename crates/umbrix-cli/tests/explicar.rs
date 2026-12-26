//! `umbrix explicar`: the pages of the errors and the explanation of programs.

mod sandbox;

use sandbox::*;

const BOOK: &str = include_str!("../src/explicar/errores.md");

/// Runs the examples of a page with their files and returns what they gave.
fn try_blocks(sb: &Sandbox, page: &str, kind: &str) -> Option<(String, std::process::Output)> {
    let mut last = None;
    for block in page.split("\n```").filter_map(|b| b.strip_prefix(kind)) {
        let (info, code) = block.split_once('\n').unwrap();
        let info = info.trim();
        if let Some(file) = info.split(' ').find_map(|w| w.strip_prefix("archivo=")) {
            sb.write(file, code);
            continue;
        }
        sb.write("main.urx", code);
        let command = match info {
            "lint" => "lint",
            "revisar" => "check",
            _ => "run",
        };
        last = Some((code.to_string(), sb.umbrix(&[command, "main.urx"])));
    }
    last
}

#[test]
fn every_wrong_example_gives_its_code_and_the_right_one_passes() {
    let sb = Sandbox::new();
    let mut problems = Vec::new();
    for page in BOOK.split("\n## ").skip(1) {
        let code = &page[..5];
        let Some((text, wrong)) = try_blocks(&sb, page, "mal") else {
            continue;
        };
        let shown = lines(&wrong.stderr);
        if wrong.status.success() || !shown.contains(&format!("[{code}]")) {
            // Without node or curl their errors are others.
            problems.push(format!("{code}: el ejemplo malo no da ese error\n{text}\n{shown}"));
        }
        let (text, right) = try_blocks(&sb, page, "bien").expect("falta el ejemplo correcto");
        if !right.status.success() {
            let shown = lines(&right.stderr);
            problems.push(format!("{code}: el ejemplo bueno falla\n{text}\n{shown}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n----------\n"));
}

#[test]
fn a_program_is_told_in_words() {
    let sb = Sandbox::new();
    sb.write(
        "datos.urx",
        "###\n  Guarda las notas. Y nada más.\n###\n\n# Escribe el archivo.\naccion guardar(notas: [int]) => fs.write(\"notas.json\", json.stringify(notas))",
    );
    sb.write(
        "main.urx",
        "###\n  main.urx — Suma notas\n###\nusar \"datos\"\nusar \"std/csv\"\n\n\
         # Solo las buenas.\naccion buenas(notas: [int], desde: int = 4) -> [int] {\n    \
         si len(notas) == 0 { dar [] }\n    dar filter(notas, \\n => n >= desde)\n}\n\
         accion baja(n: int) -> int => si n > 0 { baja(n - 1) } sino { 0 }\n\
         fijo notas = [3, 5, 6]\nbucle n en buenas(notas) {\n    decir \"Nota: {n}\"\n}\n\
         guardar(notas)\ndecir csv_stringify([\"a\"], [])\ndecir baja(3)",
    );
    let out = ok(sb.umbrix(&["explicar", "main.urx"]));
    for expected in [
        "# main.urx\n\nSuma notas\n",
        "1. Guarda en `notas` la lista `[3, 5, 6]`.\n",
        "2. Para cada `n` del resultado de `buenas` con `notas`, muestra «Nota: {n}».\n",
        "3. Llama a `guardar` con `notas`.\n",
        "### `buenas(notas, desde)` (línea 8)\n\nSolo las buenas.\n",
        "Recibe `notas` (una lista de números enteros) y `desde` (un número entero; si se omite, 4), y da una lista de números enteros.",
        "1. Si `notas` no tiene nada, da una lista vacía.\n",
        "2. Da los `n` de `notas` donde `n` es mayor o igual que `desde`.\n",
        "- `datos`: Guarda las notas\n",
        "- Escribe archivos: «notas.json» en `guardar`.\n",
        "├─ buenas\n",
        "   └─ baja (se llama a sí misma)\n",
    ] {
        assert!(out.contains(expected), "falta: {expected}\n{out}");
    }
    // The first line of the drawing is of an XML, and the text of a diagram of Mermaid.
    ok(sb.umbrix(&["explicar", "main.urx", "--diagrama", "-o", "dibujo v1.2.svg"]));
    let svg = sb.read("dibujo v1.2.svg");
    assert!(svg.starts_with("<svg ") && svg.trim_end().ends_with("</svg>"), "{svg}");
    assert!(svg.contains(">buenas</text>") && svg.contains("Usa std/csv"), "{svg}");
    let mermaid = sb.read("dibujo v1.2.mmd");
    assert!(mermaid.starts_with("flowchart LR\n") && mermaid.contains("[\"guardar\"]"), "{mermaid}");
    assert!(err(sb.umbrix(&["explicar", "no_existe.urx"])).contains("No se pudo leer"));
    sb.write("vacio.urx", "");
    assert!(ok(sb.umbrix(&["explicar", "vacio.urx"])).contains("Nada: solo calcula"));
}

/// Whatever they are, all the programs of the repository can be explained and drawn.
#[test]
fn every_example_can_be_explained() {
    let sb = Sandbox::new();
    let mut pending = vec![repo().join("examples"), repo().join("tests"), repo().join("compiler")];
    let mut count = 0;
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "urx") {
                let path = path.to_str().unwrap();
                let out = ok(sb.umbrix(&["explicar", path]));
                // Code between backquotes is always closed.
                for line in out.lines().filter(|l| !l.starts_with("```")) {
                    assert_eq!(line.matches('`').count() % 2, 0, "{path}: {line}");
                    assert!(!line.contains("  de  ") && !line.contains('\u{e000}'), "{path}: {line}");
                }
                ok(sb.umbrix(&["explicar", path, "--diagrama", "-o", "d"]));
                count += 1;
            }
        }
    }
    assert!(count > 20, "{count}");
}
