//! `umbrix guia-ia`: the whole language in a few pages, for an assistant that has never seen
//! it. The tests run every block, so it never says something that is not true.

use crate::catalog::{self, plain};

const GUIDE: &str = include_str!("guia-ia.md");

pub fn run() -> i32 {
    print!("{}", full());
    0
}

/// The guide and, taken from the catalogue, the functions and modules that there are.
pub fn full() -> String {
    let mut out = GUIDE.trim_end().to_string();
    out.push_str("\n\n## Funciones que siempre están\n\nCon `umbrix explicar nombre` se ve qué hace cada una y de qué tipo es cada valor. Lo que termina en `?` se puede omitir.\n");
    let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
    for entry in catalog::builtins().iter().filter(|e| !e.is_word && e.name != "say") {
        let module = entry.name.split_once('.').map_or("", |(m, _)| m);
        // `accion math.pow(base: num, exponente: num) -> float`
        let short = match entry.signature.split_once('(') {
            Some((_, rest)) => {
                let inside = rest.rsplit_once(')').map_or(rest, |(inside, _)| inside);
                let name = |p: &str| {
                    let optional = if p.ends_with("= ...") { "?" } else { "" };
                    format!("{}{}", p.split(':').next().unwrap_or(p), optional)
                };
                let names: Vec<String> = inside.split(", ").map(name).collect();
                format!("{}({})", entry.name, names.join(", "))
            }
            None => entry.name.clone(),
        };
        match groups.last_mut() {
            Some((last, names)) if *last == module => names.push(short),
            _ => groups.push((module, vec![short])),
        }
    }
    for (_, names) in groups {
        out.push_str(&format!("\n- `{}`", names.join("`, `")));
    }
    out.push_str("\n\n## Módulos de la librería\n\nSe importan con `usar \"std/...\"`. `umbrix explicar std/csv` muestra todo lo que tiene uno.\n");
    for module in catalog::modules() {
        let about = module.about.lines().next().unwrap_or_default();
        out.push_str(&format!("\n- `{}`: {}", module.path, about));
    }
    out.push('\n');
    out
}

/// What a new project tells the assistants that work on it.
pub fn for_project(name: &str) -> String {
    format!(
        "# {name}: instrucciones para asistentes de IA\n\nEste proyecto está escrito en Umbrix. `umbrix.toml` tiene su nombre y su archivo principal, el código está en `src/` y las pruebas en `tests/`. Antes de dar algo por terminado deben pasar `umbrix check src/main.urx --json`, `umbrix lint src/main.urx`, `umbrix test` y `umbrix fmt --revisar`.\n\nLo que sigue es la guía del lenguaje. Para actualizarla: `umbrix guia-ia`.\n\n{}",
        full()
    )
}

struct Section {
    title: &'static str,
    body: &'static str,
}

fn sections() -> Vec<Section> {
    GUIDE
        .split("\n## ")
        .skip(1)
        .map(|text| {
            let (title, body) = text.split_once('\n').unwrap_or((text, ""));
            Section { title, body }
        })
        .collect()
}

/// The parts of the guide about a topic, or the list of its topics.
pub fn examples(topic: &str) -> String {
    let sections = sections();
    let asked: Vec<String> = plain(topic)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(|w| w.trim_end_matches('s').to_string())
        .collect();
    let mut found: Vec<(usize, &Section)> = sections
        .iter()
        .map(|s| {
            let (title, body) = (plain(s.title), plain(s.body));
            let score = asked.iter().map(|w| {
                usize::from(title.contains(w.as_str())) * 20 + body.matches(w.as_str()).count().min(10)
            });
            (score.sum(), s)
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    if found.is_empty() {
        let titles: Vec<String> = sections.iter().map(|s| format!("- {}", s.title)).collect();
        let start = if asked.is_empty() { "" } else { "No hay ejemplos sobre eso. " };
        return format!("{}Temas:\n{}", start, titles.join("\n"));
    }
    let shown: Vec<String> =
        found.iter().take(2).map(|(_, s)| format!("## {}\n{}", s.title, s.body.trim_end())).collect();
    shown.join("\n\n")
}
