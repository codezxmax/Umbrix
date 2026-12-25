//! `umbrix guia-ia`: everything it says must be true, so every example runs here.

mod sandbox;

use sandbox::*;

const GUIDE: &str = include_str!("../src/guia-ia.md");

#[test]
fn every_example_shows_what_its_comments_say() {
    let sb = Sandbox::new();
    let mut problems = Vec::new();
    let mut count = 0;
    for block in GUIDE.split("\n```").filter_map(|b| b.strip_prefix("umbrix")) {
        let (info, code) = block.split_once('\n').unwrap();
        count += 1;
        sb.write("main.urx", code);
        if info.trim() == "revisar" {
            let out = sb.umbrix(&["check", "main.urx"]);
            if !out.status.success() {
                problems.push(format!("{code}\n{}", lines(&out.stderr)));
            }
            continue;
        }
        let out = sb.umbrix(&["run", "main.urx"]);
        let shown = lines(&out.stdout);
        if !out.status.success() {
            problems.push(format!("{code}\n{}", lines(&out.stderr)));
        }
        // In order, although an example may show more than it says.
        let mut rest = shown.lines();
        for expected in code.lines().filter_map(|l| l.split_once("# => ")).map(|(_, e)| e) {
            if !rest.any(|l| l == expected) {
                problems.push(format!("no mostró «{expected}»\n{shown}\n--- con\n{code}"));
                break;
            }
        }
    }
    assert!(count >= 20, "{count}");
    assert!(problems.is_empty(), "{}", problems.join("\n==========\n"));
}

#[test]
fn every_habit_of_the_table_is_recognised() {
    let sb = Sandbox::new();
    let known = [
        ("x", "dato x = 1\n"),
        ("xs", "fijo xs = [1, 2, 3]\n"),
        ("a", "fijo a = verdadero\n"),
        ("b", "fijo b = falso\n"),
        ("f", "accion f(n) => n\n"),
        ("A", "estructura A { }\n"),
    ];
    // Everything except what the row declares itself.
    let head = |code: &str| -> String {
        let declares = |name: &str| {
            ["accion", "fijo", "dato", "estructura", "class"]
                .iter()
                .any(|w| code.starts_with(&format!("{w} {name}")))
        };
        known.iter().filter(|(name, _)| !declares(name)).map(|(_, code)| *code).collect()
    };
    let mut problems = Vec::new();
    let mut count = 0;
    for row in GUIDE.lines().filter(|l| l.starts_with("| `")) {
        let cells: Vec<&str> = row.split(" | ").map(|c| c.trim_matches(['|', ' '])).collect();
        let code = |cell: &str| cell[1..cell.len() - 1].to_string();
        let (theirs, ours, error) = (code(cells[0]), code(cells[1]), cells[2]);
        count += 1;
        // `x = 1` is only a mistake when nothing declared it before.
        let before = if error == "U0004" { String::new() } else { head(&theirs) };
        sb.write("main.urx", &format!("{before}{theirs}\n"));
        let out = lines(&sb.umbrix(&["check", "main.urx"]).stderr);
        if !out.contains(&format!("[{error}]")) {
            problems.push(format!("`{theirs}` no da {error}:\n{out}"));
        }
        // `dar` and `parar` belong inside something.
        let ours = if ours.starts_with("dar") { format!("accion g() {{ {ours} }}") } else { ours };
        sb.write("main.urx", &format!("{}{ours}\n", head(&ours)));
        let out = sb.umbrix(&["check", "main.urx"]);
        if !out.status.success() {
            problems.push(format!("`{ours}` no es correcto:\n{}", lines(&out.stderr)));
        }
    }
    assert!(count > 25, "{count}");
    assert!(problems.is_empty(), "{}", problems.join("\n==========\n"));
}

#[test]
fn projects_bring_the_guide_and_it_stays_short() {
    let sb = Sandbox::new();
    let guide = ok(sb.umbrix(&["guia-ia"]));
    let words = guide.split_whitespace().count();
    assert!((3000..6000).contains(&words), "{words} palabras");
    // The lists of functions and modules come from the program itself.
    for expected in ["`fs.read(ruta)`", "`csv.parse(texto, separador?)`", "- `std/tabla`: "] {
        assert!(guide.contains(expected), "{expected}");
    }
    ok(sb.umbrix(&["new", "Mi café"]));
    let agents = sb.read("Mi café/AGENTS.md");
    assert!(agents.starts_with("# Mi café: instrucciones") && agents.contains(guide.trim_end()));
}
