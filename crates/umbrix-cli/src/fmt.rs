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

        if trimmed.starts_with("###") {
            out.push(format!("{}{}", "    ".repeat(indent), trimmed));
            if trimmed == "###" || !trimmed[3..].contains("###") {
                in_block_comment = !in_block_comment;
            }
            continue;
        }

        if in_block_comment {
            out.push(format!("{}  {}", "    ".repeat(indent), trimmed));
            continue;
        }

        if trimmed.starts_with('}') {
            indent = indent.saturating_sub(1);
        }

        let extra_pipe = if trimmed.starts_with("|>") { 1 } else { 0 };
        out.push(format!("{}{}", "    ".repeat(indent + extra_pipe), trimmed));

        let opens = trimmed.chars().filter(|&c| c == '{').count();
        let closes = trimmed.chars().filter(|&c| c == '}').count();
        if opens > closes {
            indent += opens - closes;
        } else if closes > opens && !trimmed.starts_with('}') {
            indent = indent.saturating_sub(closes - opens);
        }
    }

    let mut result = out.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result
}
