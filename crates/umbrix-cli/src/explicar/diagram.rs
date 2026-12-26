//! `umbrix explicar programa.urx --diagrama`: who calls whom, as a drawing (SVG) and as text
//! for documents (Mermaid).

use super::program::Overview;
use std::collections::{BTreeMap, BTreeSet};
use umbrix_eval::stdlib::escape_html;

const BOX_HEIGHT: usize = 34;
const GAP_Y: usize = 14;
const GAP_X: usize = 70;
const MARGIN: usize = 24;
const LETTER: usize = 8;
const MAX_LABEL: usize = 34;

/// One color per file. Dark text is readable on all.
const COLORS: &[(&str, &str)] = &[
    ("#dbeafe", "#2563eb"),
    ("#dcfce7", "#16a34a"),
    ("#fef3c7", "#d97706"),
    ("#fce7f3", "#db2777"),
    ("#ede9fe", "#7c3aed"),
    ("#cffafe", "#0891b2"),
];

struct Node {
    label: String,
    /// The position of its file among the own ones.
    group: usize,
    /// How far it is from the program.
    level: usize,
}

struct Graph {
    nodes: Vec<Node>,
    edges: Vec<(usize, usize)>,
    /// The names of the files, in order.
    groups: Vec<String>,
    /// The modules of the library, with the files that use them.
    library: BTreeMap<String, BTreeSet<usize>>,
}

fn graph(o: &Overview) -> Graph {
    let mut groups: Vec<u32> = Vec::new();
    for action in &o.actions {
        if !groups.contains(&action.file) {
            groups.push(action.file);
        }
    }
    // What is loose in a module only matters if something uses it from there.
    let matters = |i: usize| i == 0 || !o.actions[i].id.starts_with('<') || !o.calls[i].is_empty();
    let mut position: BTreeMap<usize, usize> = BTreeMap::new();
    let mut nodes: Vec<Node> = Vec::new();
    for (i, action) in o.actions.iter().enumerate().filter(|(i, _)| matters(*i)) {
        position.insert(i, nodes.len());
        nodes.push(Node {
            label: action.label.clone(),
            group: groups.iter().position(|f| *f == action.file).unwrap_or(0),
            level: 0,
        });
    }
    let mut edges = Vec::new();
    for (from, calls) in o.calls.iter().enumerate() {
        for to in calls {
            if let (Some(a), Some(b)) = (position.get(&from), position.get(to)) {
                edges.push((*a, *b));
            }
        }
    }
    let mut library: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (action, uses) in o.actions.iter().zip(&o.uses) {
        for module in uses {
            let users = library.entry(module.clone()).or_default();
            users.extend(groups.iter().position(|f| *f == action.file));
        }
    }
    let groups = groups.iter().map(|f| o.file_label(*f)).collect();
    let mut out = Graph {
        nodes,
        edges,
        groups,
        library,
    };
    out.set_levels();
    out
}

impl Graph {
    /// Each box goes to the right of the ones that call it, except in a circle.
    fn set_levels(&mut self) {
        // The edges that go back, found by walking from the program and then from the rest.
        let mut back: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut state = vec![0u8; self.nodes.len()];
        for start in 0..self.nodes.len() {
            let mut pending = vec![(start, false)];
            while let Some((n, is_done)) = pending.pop() {
                if is_done {
                    state[n] = 2;
                    continue;
                }
                if state[n] != 0 {
                    continue;
                }
                state[n] = 1;
                pending.push((n, true));
                for &(a, b) in self.edges.iter().filter(|(a, _)| *a == n) {
                    match state[b] {
                        1 => {
                            back.insert((a, b));
                        }
                        0 => pending.push((b, false)),
                        _ => {}
                    }
                }
            }
        }
        for _ in 0..self.nodes.len() {
            let mut changed = false;
            for &(a, b) in self.edges.iter().filter(|e| !back.contains(e)) {
                let level = self.nodes[a].level + 1;
                if self.nodes[b].level < level && level < self.nodes.len() {
                    self.nodes[b].level = level;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
}

pub fn mermaid(o: &Overview) -> String {
    let g = graph(o);
    let mut out = String::from("flowchart LR\n");
    let quote = |text: &str| text.replace('"', "#quot;").replace(['<', '>'], "");
    for (i, group) in g.groups.iter().enumerate() {
        out.push_str(&format!("    subgraph archivo{}[\"{}\"]\n", i, quote(group)));
        for (n, node) in g.nodes.iter().enumerate().filter(|(_, n)| n.group == i) {
            let (open, close) = if n == 0 { ("([", "])") } else { ("[", "]") };
            out.push_str(&format!("        n{}{}\"{}\"{}\n", n, open, quote(&node.label), close));
        }
        out.push_str("    end\n");
    }
    for (a, b) in &g.edges {
        out.push_str(&format!("    n{} --> n{}\n", a, b));
    }
    for (i, (module, users)) in g.library.iter().enumerate() {
        out.push_str(&format!("    m{}[[\"{}\"]]\n", i, quote(module)));
        for user in users {
            out.push_str(&format!("    archivo{} -.-> m{}\n", user, i));
        }
    }
    out
}

fn short(label: &str) -> String {
    if label.chars().count() <= MAX_LABEL {
        return label.to_string();
    }
    let start: String = label.chars().take(MAX_LABEL - 1).collect();
    format!("{}…", start)
}

pub fn svg(o: &Overview, title: &str) -> String {
    let g = graph(o);
    let width_of = |label: &str| short(label).chars().count() * LETTER + 28;
    let levels = g.nodes.iter().map(|n| n.level).max().unwrap_or(0) + 1;
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); levels];
    for (i, node) in g.nodes.iter().enumerate() {
        columns[node.level].push(i);
    }
    // Close to the ones that call them, so the lines cross less.
    for _ in 0..3 {
        let mut place = vec![0.0f64; g.nodes.len()];
        for column in &columns {
            for (y, n) in column.iter().enumerate() {
                place[*n] = y as f64 / column.len().max(1) as f64;
            }
        }
        for column in columns.iter_mut().skip(1) {
            let middle = |n: usize| {
                let callers: Vec<f64> =
                    g.edges.iter().filter(|(_, b)| *b == n).map(|(a, _)| place[*a]).collect();
                match callers.len() {
                    0 => place[n],
                    count => callers.iter().sum::<f64>() / count as f64,
                }
            };
            column.sort_by(|a, b| middle(*a).total_cmp(&middle(*b)));
        }
    }
    let widths: Vec<usize> = columns
        .iter()
        .map(|c| c.iter().map(|n| width_of(&g.nodes[*n].label)).max().unwrap_or(0))
        .collect();
    let tallest = columns.iter().map(Vec::len).max().unwrap_or(1);
    let top = MARGIN + 34;
    let body = tallest * (BOX_HEIGHT + GAP_Y) - GAP_Y;
    let mut position = vec![(0usize, 0usize, 0usize); g.nodes.len()];
    let mut x = MARGIN;
    for (column, width) in columns.iter().zip(&widths) {
        let used = column.len() * (BOX_HEIGHT + GAP_Y) - GAP_Y.min(column.len() * GAP_Y);
        let mut y = top + (body - used.min(body)) / 2;
        for n in column {
            position[*n] = (x, y, *width);
            y += BOX_HEIGHT + GAP_Y;
        }
        x += width + GAP_X;
    }
    // The name of each file next to its color.
    let mut legend = String::new();
    let mut left = MARGIN;
    let legend_y = top + body + 22;
    let files = g.groups.iter().enumerate().map(|(i, name)| (name, COLORS[i % COLORS.len()]));
    for (name, (fill, line)) in files {
        legend.push_str(&format!(
            "<rect x=\"{left}\" y=\"{}\" width=\"12\" height=\"12\" rx=\"3\" fill=\"{fill}\" stroke=\"{line}\"/><text x=\"{}\" y=\"{}\" font-size=\"12\">{}</text>\n",
            legend_y,
            left + 18,
            legend_y + 10,
            escape_html(name)
        ));
        left += 18 + name.chars().count() * 7 + 24;
    }
    let mut tall = legend_y + 12 + MARGIN;
    if !g.library.is_empty() {
        let names: Vec<&str> = g.library.keys().map(String::as_str).collect();
        let text = format!("Usa {}", names.join(", "));
        legend.push_str(&format!(
            "<text x=\"{MARGIN}\" y=\"{}\" font-size=\"12\" fill=\"#475569\">{}</text>\n",
            legend_y + 34,
            escape_html(&text)
        ));
        left = left.max(MARGIN + text.chars().count() * 7);
        tall += 24;
    }
    let wide = (x - GAP_X + MARGIN).max(left + MARGIN).max(title.chars().count() * 9 + 2 * MARGIN);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {wide} {tall}\" width=\"{wide}\" height=\"{tall}\" font-family=\"system-ui, sans-serif\" fill=\"#0f172a\" role=\"img\">\n<title>{0}</title>\n<rect width=\"{wide}\" height=\"{tall}\" rx=\"10\" fill=\"#ffffff\"/>\n<defs><marker id=\"punta\" viewBox=\"0 0 8 8\" refX=\"7\" refY=\"4\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M0 0 8 4 0 8z\" fill=\"#94a3b8\"/></marker></defs>\n<text x=\"{MARGIN}\" y=\"{1}\" font-size=\"16\" font-weight=\"600\">{0}</text>\n",
        escape_html(title),
        MARGIN + 10
    );
    for (a, b) in &g.edges {
        let ((ax, ay, aw), (bx, by, bw)) = (position[*a], position[*b]);
        let half = BOX_HEIGHT / 2;
        let path = if a == b {
            let (x, y) = (ax + aw, ay + half);
            format!("M{x} {} C{} {}, {} {}, {x} {}", y - 6, x + 30, y - 22, x + 30, y + 22, y + 6)
        } else if bx > ax {
            let (x1, y1, x2, y2) = (ax + aw, ay + half, bx, by + half);
            let bend = (x2 - x1) / 2;
            format!("M{x1} {y1} C{} {y1}, {} {y2}, {x2} {y2}", x1 + bend, x2 - bend)
        } else {
            // Back to one that comes before: under both boxes.
            let (x1, y1, x2, y2) = (ax + aw / 2, ay + BOX_HEIGHT, bx + bw / 2, by + BOX_HEIGHT);
            let low = y1.max(y2) + 26;
            format!("M{x1} {y1} C{x1} {low}, {x2} {low}, {x2} {y2}")
        };
        out.push_str(&format!(
            "<path d=\"{path}\" fill=\"none\" stroke=\"#94a3b8\" stroke-width=\"1.5\" marker-end=\"url(#punta)\"/>\n"
        ));
    }
    for (i, node) in g.nodes.iter().enumerate() {
        let (x, y, width) = position[i];
        let (fill, line) = COLORS[node.group % COLORS.len()];
        let round = if i == 0 { BOX_HEIGHT / 2 } else { 7 };
        out.push_str(&format!(
            "<g><title>{}</title><rect x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{BOX_HEIGHT}\" rx=\"{round}\" fill=\"{fill}\" stroke=\"{line}\"/><text x=\"{}\" y=\"{}\" font-size=\"13\" text-anchor=\"middle\">{}</text></g>\n",
            escape_html(&node.label),
            x + width / 2,
            y + BOX_HEIGHT / 2 + 5,
            escape_html(&short(&node.label))
        ));
    }
    out.push_str(&legend);
    out.push_str("</svg>\n");
    out
}
