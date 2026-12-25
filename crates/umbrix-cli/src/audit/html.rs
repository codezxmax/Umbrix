//! Where a value falls inside the HTML that a program writes by hand.

/// Escaping is enough in the text and between the quotes of most attributes. For the rest, why
/// it is not.
pub fn problem_after(html: &str) -> Option<&'static str> {
    let lower = html.to_ascii_lowercase();
    if is_inside(&lower, "script") {
        return Some("está dentro de un <script>, donde escaparlo no sirve");
    }
    if is_inside(&lower, "style") {
        return None;
    }
    let tag = lower.rfind('<')?;
    let inside = &lower[tag..];
    let mut quote = None;
    let mut name = String::new();
    let mut last_name = String::new();
    let mut is_value = false;
    let mut since = String::new();
    for c in inside.chars().skip(1) {
        match quote {
            Some(q) if c == q => {
                quote = None;
                is_value = false;
            }
            Some(_) => since.push(c),
            None if c == '>' => return None,
            None if is_value && (c == '"' || c == '\'') => {
                quote = Some(c);
                since.clear();
            }
            None if c == '=' => {
                last_name = std::mem::take(&mut name);
                is_value = true;
                since.clear();
            }
            None if c.is_whitespace() => {
                name.clear();
                is_value = is_value && since.is_empty();
            }
            None if is_value => since.push(c),
            None => name.push(c),
        }
    }
    if quote.is_none() {
        return is_value.then_some("está en un atributo sin comillas, donde un espacio basta para agregar otro atributo");
    }
    if last_name.starts_with("on") {
        return Some("está en un atributo que ejecuta código, como onclick");
    }
    let is_address = matches!(
        last_name.as_str(),
        "href" | "src" | "action" | "formaction" | "xlink:href" | "data"
    );
    (is_address && since.trim().is_empty())
        .then_some("es una dirección completa, y \"javascript:...\" también es una dirección")
}

/// Whether the text ends between `<tag ...>` and `</tag`.
fn is_inside(lower: &str, tag: &str) -> bool {
    let Some(open) = lower.rfind(&format!("<{tag}")) else {
        return false;
    };
    let rest = &lower[open..];
    rest.contains('>') && !rest.contains(&format!("</{tag}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_is_enough_almost_everywhere() {
        for fine in [
            "", "hola", "<p>", "<p title=\"", "<a href=\"/x/", "<a href='/", "<p class=\"a\" title='b ", "1 < 2 y ",
            "<script>x</script><p>", "<style>a{color:", "<a href=\"x\">", "<input value=\"",
        ] {
            assert_eq!(problem_after(fine), None, "{fine}");
        }
        for bad in [
            "<script>var x = \"", "<SCRIPT type=\"a\">", "<a href=\"", "<a class=\"b\" href='", "<img src=\"",
            "<p class=", "<p class=a", "<b onclick=\"f('", "<form action=\"",
        ] {
            assert!(problem_after(bad).is_some(), "{bad}");
        }
    }
}
