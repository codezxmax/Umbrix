/// Formats Umbrix (.urx) source code with clean 4-space indentation and consistent spacing.
pub fn format_source(source: &str) -> String {
    let mut out = Vec::new();
    let mut indent: usize = 0;
    let mut in_block_comment = false;

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !out.last().is_some_and(|l: &String| l.is_empty()) {
                out.push(String::new());
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("###") {
            out.push(format!("{}{}", "    ".repeat(indent), trimmed));
            if !rest.contains("###") {
                in_block_comment = !in_block_comment;
            }
            continue;
        }

        if in_block_comment {
            out.push(format!("{}  {}", "    ".repeat(indent), trimmed));
            continue;
        }

        let (opens, mut closes) = count_braces(trimmed);
        if trimmed.starts_with('}') {
            indent = indent.saturating_sub(1);
            closes = closes.saturating_sub(1);
        }

        let extra_pipe = if trimmed.starts_with("|>") { 1 } else { 0 };
        out.push(format!("{}{}", "    ".repeat(indent + extra_pipe), trimmed));
        indent = (indent + opens).saturating_sub(closes);
    }

    let mut result = out.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// Braces that open or close blocks, leaving out the ones in texts and comments.
fn count_braces(line: &str) -> (usize, usize) {
    let (mut opens, mut closes, mut in_text) = (0, 0, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_text => {
                chars.next();
            }
            '"' => in_text = !in_text,
            '#' if !in_text => break,
            '{' if !in_text => opens += 1,
            '}' if !in_text => closes += 1,
            _ => {}
        }
    }
    (opens, closes)
}

#[cfg(test)]
mod tests {
    use super::format_source;

    #[test]
    fn else_branches_stay_indented() {
        let src = "when x {\n    say 1\n} else {\n    say 2\n}\nsay 3\n";
        assert_eq!(format_source(src), src);
    }

    #[test]
    fn braces_in_texts_do_not_change_indentation() {
        let src = "act f() {\nsay \"\\{ {1} \\\"{\" # }\nsay 2\n}\nsay 3\n";
        assert_eq!(
            format_source(src),
            "act f() {\n    say \"\\{ {1} \\\"{\" # }\n    say 2\n}\nsay 3\n"
        );
    }
}
