use umbrix_ast::Diagnostic;
use umbrix_lexer::{Lexer, TokenKind};

/// What the lexer knows about one line of the source.
#[derive(Default, Clone)]
struct Line {
    opens: usize,
    closes: usize,
    /// Continues a text that started on an earlier line, so its spaces are content.
    inside_text: bool,
}

/// Formats Umbrix (.urx) source code with clean 4-space indentation and consistent
/// spacing. Code that cannot be read is left alone and its errors returned.
pub fn format_source(source: &str) -> Result<String, Vec<Diagnostic>> {
    let mut info = vec![Line::default(); source.lines().count() + 1];
    for tok in Lexer::tokenize(source)? {
        let line = tok.span.line - 1;
        match tok.kind {
            TokenKind::LBrace => info[line].opens += 1,
            TokenKind::RBrace => info[line].closes += 1,
            TokenKind::Text(_) | TokenKind::TemplateText(_) => {
                let breaks = source[tok.span.start..tok.span.end].matches('\n').count();
                for l in &mut info[line + 1..=line + breaks] {
                    l.inside_text = true;
                }
            }
            _ => {}
        }
    }

    let mut out: Vec<String> = Vec::new();
    let mut indent: usize = 0;
    let mut in_block_comment = false;
    for (raw_line, info) in source.lines().zip(info) {
        let trimmed = raw_line.trim();
        let mut closes = info.closes;
        if info.inside_text {
            out.push(raw_line.to_string());
        } else if trimmed.is_empty() {
            if !out.last().is_some_and(|l| l.is_empty()) {
                out.push(String::new());
            }
        } else if let Some(rest) = trimmed.strip_prefix("###") {
            out.push(format!("{}{}", "    ".repeat(indent), trimmed));
            if !rest.contains("###") {
                in_block_comment = !in_block_comment;
            }
        } else if in_block_comment {
            out.push(format!("{}  {}", "    ".repeat(indent), trimmed));
        } else {
            if trimmed.starts_with('}') {
                indent = indent.saturating_sub(1);
                closes = closes.saturating_sub(1);
            }
            let extra_pipe = usize::from(trimmed.starts_with("|>"));
            out.push(format!("{}{}", "    ".repeat(indent + extra_pipe), trimmed));
        }
        indent = (indent + info.opens).saturating_sub(closes);
    }

    let mut result = out.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::format_source;

    #[test]
    fn else_branches_stay_indented() {
        let src = "when x {\n    say 1\n} else {\n    say 2\n}\nsay 3\n";
        assert_eq!(format_source(src).unwrap(), src);
    }

    #[test]
    fn braces_in_texts_do_not_change_indentation() {
        let src = "act f() {\nsay \"\\{ {g(\"}\")} \\\"\\{\" # }\nsay 2\n}\nsay 3\n";
        assert_eq!(
            format_source(src).unwrap(),
            "act f() {\n    say \"\\{ {g(\"}\")} \\\"\\{\" # }\n    say 2\n}\nsay 3\n"
        );
    }

    #[test]
    fn multiline_texts_are_not_touched() {
        let src = "act f() {\n    give '''\n  a {\n\n\n      b\n  '''\n}\n";
        assert_eq!(format_source(src).unwrap(), src);
    }

    #[test]
    fn code_with_errors_is_refused() {
        assert!(format_source("say \"abierto\nsay 2\n").is_err());
    }
}
