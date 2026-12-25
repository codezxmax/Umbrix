//! Zero-dependency native Regular Expression engine for Umbrix v0.6.0.
//! Supports: literals, `.`, `^`, `$`, `[a-z]`, `[0-9]`, `[^...]`, `\d`, `\w`, `\s`,
//! quantifiers `*`, `+`, `?`, non-greedy `*?`, `+?`, and capture groups `(...)`.

#[derive(Debug, Clone)]
enum Atom {
    Literal(char),
    Any,
    Digit,
    Word,
    Space,
    Class { negated: bool, ranges: Vec<(char, char)> },
    CapStart,
    CapEnd,
    AnchorStart,
    AnchorEnd,
}

#[derive(Debug, Clone)]
enum Quant {
    One,
    ZeroOrMore { lazy: bool },
    OneOrMore { lazy: bool },
    Optional,
}

#[derive(Debug, Clone)]
struct Node {
    atom: Atom,
    quant: Quant,
}

pub fn regex_is_match(pattern: &str, text: &str) -> Result<bool, String> {
    let nodes = compile(pattern)?;
    let chars: Vec<char> = text.chars().collect();
    Ok(find_next(&nodes, &chars, 0).is_some())
}

pub fn regex_find_all(pattern: &str, text: &str) -> Result<Vec<String>, String> {
    let nodes = compile(pattern)?;
    let chars: Vec<char> = text.chars().collect();
    let mut results = Vec::new();
    let mut pos = 0;

    while pos <= chars.len() {
        let Some((start, end, cap)) = find_next(&nodes, &chars, pos) else {
            break;
        };
        if let Some(c) = cap {
            results.push(c);
        } else {
            results.push(chars[start..end].iter().collect());
        }
        pos = if end > start { end } else { start + 1 };
    }
    Ok(results)
}

pub fn regex_replace_all(pattern: &str, replacement: &str, text: &str) -> Result<String, String> {
    let nodes = compile(pattern)?;
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut pos = 0;

    while pos <= chars.len() {
        let Some((start, end, _)) = find_next(&nodes, &chars, pos) else {
            out.extend(&chars[pos..]);
            break;
        };
        out.extend(&chars[pos..start]);
        out.push_str(replacement);
        if end == start {
            if start < chars.len() {
                out.push(chars[start]);
            }
            pos = start + 1;
        } else {
            pos = end;
        }
    }
    Ok(out)
}

fn find_next(nodes: &[Node], chars: &[char], from: usize) -> Option<(usize, usize, Option<String>)> {
    for start in from..=chars.len() {
        let mut cap_start = None;
        let mut cap = None;
        if let Some(end) = match_seq(nodes, 0, chars, start, &mut cap_start, &mut cap) {
            return Some((start, end, cap));
        }
    }
    None
}

fn match_seq(
    nodes: &[Node],
    idx: usize,
    chars: &[char],
    pos: usize,
    cap_start: &mut Option<usize>,
    cap: &mut Option<String>,
) -> Option<usize> {
    if idx >= nodes.len() {
        return Some(pos);
    }
    let node = &nodes[idx];
    if matches!(node.atom, Atom::CapStart) {
        let mut cs = Some(pos);
        let mut c = cap.clone();
        if let Some(end) = match_seq(nodes, idx + 1, chars, pos, &mut cs, &mut c) {
            *cap_start = cs;
            *cap = c;
            return Some(end);
        }
        return None;
    }
    if matches!(node.atom, Atom::CapEnd) {
        let mut cs = *cap_start;
        let mut c = cap.clone();
        if c.is_none() {
            if let Some(s) = cs {
                c = Some(chars[s..pos].iter().collect());
            }
        }
        if let Some(end) = match_seq(nodes, idx + 1, chars, pos, &mut cs, &mut c) {
            *cap_start = cs;
            *cap = c;
            return Some(end);
        }
        return None;
    }

    match node.quant {
        Quant::One => {
            let next_pos = match_atom(&node.atom, chars, pos)?;
            match_seq(nodes, idx + 1, chars, next_pos, cap_start, cap)
        }
        Quant::Optional => {
            if let Some(next_pos) = match_atom(&node.atom, chars, pos) {
                let mut cs = *cap_start;
                let mut c = cap.clone();
                if let Some(end) = match_seq(nodes, idx + 1, chars, next_pos, &mut cs, &mut c) {
                    *cap_start = cs;
                    *cap = c;
                    return Some(end);
                }
            }
            match_seq(nodes, idx + 1, chars, pos, cap_start, cap)
        }
        Quant::ZeroOrMore { lazy } => {
            if lazy {
                let mut cs = *cap_start;
                let mut c = cap.clone();
                if let Some(end) = match_seq(nodes, idx + 1, chars, pos, &mut cs, &mut c) {
                    *cap_start = cs;
                    *cap = c;
                    return Some(end);
                }
                if let Some(next_pos) = match_atom(&node.atom, chars, pos) {
                    if next_pos > pos {
                        return match_seq(nodes, idx, chars, next_pos, cap_start, cap);
                    }
                }
                None
            } else {
                let mut positions = vec![pos];
                let mut cur = pos;
                while let Some(next_pos) = match_atom(&node.atom, chars, cur) {
                    if next_pos == cur {
                        break;
                    }
                    cur = next_pos;
                    positions.push(cur);
                }
                for &p in positions.iter().rev() {
                    let mut cs = *cap_start;
                    let mut c = cap.clone();
                    if let Some(end) = match_seq(nodes, idx + 1, chars, p, &mut cs, &mut c) {
                        *cap_start = cs;
                        *cap = c;
                        return Some(end);
                    }
                }
                None
            }
        }
        Quant::OneOrMore { lazy } => {
            let first = match_atom(&node.atom, chars, pos)?;
            let rest_node = Node {
                atom: node.atom.clone(),
                quant: Quant::ZeroOrMore { lazy },
            };
            let mut rest_nodes = vec![rest_node];
            rest_nodes.extend_from_slice(&nodes[idx + 1..]);
            match_seq(&rest_nodes, 0, chars, first, cap_start, cap)
        }
    }
}

fn match_atom(atom: &Atom, chars: &[char], pos: usize) -> Option<usize> {
    match atom {
        Atom::AnchorStart => (pos == 0).then_some(pos),
        Atom::AnchorEnd => (pos == chars.len()).then_some(pos),
        _ => {
            let &c = chars.get(pos)?;
            let ok = match atom {
                Atom::Literal(l) => c == *l,
                Atom::Any => c != '\n',
                Atom::Digit => c.is_ascii_digit(),
                Atom::Word => c.is_alphanumeric() || c == '_',
                Atom::Space => c.is_whitespace(),
                Atom::Class { negated, ranges } => {
                    let in_set = ranges.iter().any(|&(lo, hi)| c >= lo && c <= hi);
                    if *negated { !in_set } else { in_set }
                }
                _ => false,
            };
            ok.then_some(pos + 1)
        }
    }
}

fn compile(pattern: &str) -> Result<Vec<Node>, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut pos = 0;
    parse_nodes(&chars, &mut pos, false)
}

fn parse_nodes(chars: &[char], pos: &mut usize, stop_rparen: bool) -> Result<Vec<Node>, String> {
    let mut nodes = Vec::new();
    while *pos < chars.len() {
        let c = chars[*pos];
        if stop_rparen && c == ')' {
            *pos += 1;
            return Ok(nodes);
        }
        *pos += 1;
        let atom = match c {
            '^' => Atom::AnchorStart,
            '$' => Atom::AnchorEnd,
            '.' => Atom::Any,
            '\\' => {
                let esc = *chars
                    .get(*pos)
                    .ok_or_else(|| "Escape '\\' incompleto en regex".to_string())?;
                *pos += 1;
                match esc {
                    'd' => Atom::Digit,
                    'w' => Atom::Word,
                    's' => Atom::Space,
                    'n' => Atom::Literal('\n'),
                    't' => Atom::Literal('\t'),
                    other => Atom::Literal(other),
                }
            }
            '[' => parse_class(chars, pos)?,
            '(' => {
                nodes.push(Node {
                    atom: Atom::CapStart,
                    quant: Quant::One,
                });
                let inner = parse_nodes(chars, pos, true)?;
                nodes.extend(inner);
                nodes.push(Node {
                    atom: Atom::CapEnd,
                    quant: Quant::One,
                });
                continue;
            }
            other => Atom::Literal(other),
        };

        let quant = if let Some(&q) = chars.get(*pos) {
            match q {
                '*' => {
                    *pos += 1;
                    let lazy = chars.get(*pos) == Some(&'?');
                    if lazy {
                        *pos += 1;
                    }
                    Quant::ZeroOrMore { lazy }
                }
                '+' => {
                    *pos += 1;
                    let lazy = chars.get(*pos) == Some(&'?');
                    if lazy {
                        *pos += 1;
                    }
                    Quant::OneOrMore { lazy }
                }
                '?' => {
                    *pos += 1;
                    Quant::Optional
                }
                _ => Quant::One,
            }
        } else {
            Quant::One
        };

        nodes.push(Node { atom, quant });
    }
    Ok(nodes)
}

fn parse_class(chars: &[char], pos: &mut usize) -> Result<Atom, String> {
    let negated = if chars.get(*pos) == Some(&'^') {
        *pos += 1;
        true
    } else {
        false
    };
    let mut ranges = Vec::new();
    while *pos < chars.len() {
        let c = chars[*pos];
        *pos += 1;
        if c == ']' {
            return Ok(Atom::Class { negated, ranges });
        }
        let ch = if c == '\\' {
            let esc = *chars.get(*pos).ok_or_else(|| "Escape incompleto en [...]".to_string())?;
            *pos += 1;
            esc
        } else {
            c
        };
        if chars.get(*pos) == Some(&'-') && chars.get(*pos + 1).is_some_and(|&n| n != ']') {
            *pos += 1;
            let hi = chars[*pos];
            *pos += 1;
            ranges.push((ch, hi));
        } else {
            ranges.push((ch, ch));
        }
    }
    Err("Clase de caracteres '[' sin cerrar en regex".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_regex_matches_finds_and_replaces() {
        assert!(regex_is_match("[0-9]+", "Umbrix 2026").unwrap());
        assert_eq!(
            regex_find_all("[0-9]+", "v1 y v20 y v300").unwrap(),
            vec!["1", "20", "300"]
        );
        assert_eq!(
            regex_replace_all("[0-9]+", "X", "a1b2").unwrap(),
            "aXbX"
        );
        assert_eq!(
            regex_find_all("<title[^>]*>(.*?)</title>", "<html><title>Portal Umbrix</title></html>")
                .unwrap(),
            vec!["Portal Umbrix"]
        );
    }
}
