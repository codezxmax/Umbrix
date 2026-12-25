//! The page of each error: `errores.md`, read once.

use crate::lsp::json;
use std::sync::OnceLock;
use umbrix_eval::Value;

pub const BOOK: &str = include_str!("errores.md");

pub struct Example {
    pub code: &'static str,
    /// Another file that the example needs.
    pub file: Option<&'static str>,
}

pub struct Page {
    pub code: &'static str,
    pub title: &'static str,
    /// What it means and, after the examples, why.
    pub meaning: String,
    pub reason: String,
    pub wrong: Vec<Example>,
    pub right: Vec<Example>,
}

pub fn all() -> &'static [Page] {
    static PAGES: OnceLock<Vec<Page>> = OnceLock::new();
    PAGES.get_or_init(|| BOOK.split("\n## ").skip(1).map(read).collect())
}

pub fn find(code: &str) -> Option<&'static Page> {
    all().iter().find(|p| p.code.eq_ignore_ascii_case(code))
}

fn read(text: &'static str) -> Page {
    let (title, mut rest) = text.split_once('\n').unwrap_or((text, ""));
    let (code, title) = title.split_once(" — ").unwrap_or((title, ""));
    let mut page = Page {
        code,
        title,
        meaning: String::new(),
        reason: String::new(),
        wrong: Vec::new(),
        right: Vec::new(),
    };
    while let Some((before, after)) = rest.split_once("```") {
        let (info, block) = after.split_once('\n').unwrap_or((after, ""));
        let (block, next) = block.split_once("\n```").unwrap_or((block, ""));
        let example = Example {
            code: block,
            file: info.split(' ').find_map(|w| w.strip_prefix("archivo=")),
        };
        add(&mut page, before);
        if info.starts_with("mal") {
            page.wrong.push(example);
        } else {
            page.right.push(example);
        }
        rest = next;
    }
    add(&mut page, rest);
    page
}

fn add(page: &mut Page, text: &str) {
    let part = if page.right.is_empty() { &mut page.meaning } else { &mut page.reason };
    let text = text.trim();
    if !text.is_empty() {
        if !part.is_empty() {
            part.push_str("\n\n");
        }
        part.push_str(text);
    }
}

fn block(examples: &[Example]) -> String {
    let mut out = String::new();
    for example in examples {
        if let Some(file) = example.file {
            out.push_str(&format!("    # {}\n", file));
        }
        for line in example.code.lines() {
            out.push_str(format!("    {}", line).trim_end());
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

impl Page {
    /// As the terminal shows it.
    pub fn show(&self) -> String {
        let mut out = format!("{} — {}\n\n{}\n", self.code, self.title, self.meaning);
        if !self.wrong.is_empty() {
            out.push_str(&format!("\nDa este error:\n\n{}", block(&self.wrong)));
        }
        if !self.right.is_empty() {
            out.push_str(&format!("Así funciona:\n\n{}", block(&self.right)));
        }
        if !self.reason.is_empty() {
            out.push_str(&format!("{}\n", self.reason));
        }
        out
    }

    pub fn data(&self) -> Value {
        let list = |examples: &[Example]| {
            json::list(examples.iter().map(|e| {
                json::object([
                    ("archivo", json::text(e.file.unwrap_or("programa.urx"))),
                    ("codigo", json::text(e.code)),
                ])
            }))
        };
        json::object([
            ("codigo", json::text(self.code)),
            ("titulo", json::text(self.title)),
            ("significado", json::text(&self.meaning)),
            ("mal", list(&self.wrong)),
            ("bien", list(&self.right)),
            ("razon", json::text(&self.reason)),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_its_page_and_every_page_its_code() {
        let mut codes = umbrix_ast::codes::all();
        codes.extend(umbrix_eval::foreign::codes());
        codes.sort_unstable();
        codes.dedup();
        let pages: Vec<&str> = all().iter().map(|p| p.code).collect();
        assert_eq!(pages, codes);
        for page in all() {
            assert!(!page.title.is_empty() && !page.meaning.is_empty(), "{}", page.code);
            assert_eq!(page.wrong.is_empty(), page.right.is_empty(), "{}", page.code);
        }
    }
}
