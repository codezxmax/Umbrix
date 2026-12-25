//! Formats written after a colon in an interpolation: `{precio:.2}`, `{total:miles}`.

pub const HELP: &str = "Ejemplos: {x:.2} dos decimales, {x:miles} separa los miles, {x:miles.2}, \
{x:.1%} porcentaje, {x:05} ceros a la izquierda, {x:>10}, {x:<10} y {x:^10} para alinear, {x:x} y {x:b}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Default,
    Left,
    Right,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Plain,
    Percent,
    Hex,
    Binary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Format {
    pub align: Align,
    /// Fills with zeros instead of spaces.
    pub zeros: bool,
    pub width: usize,
    /// `1.234.567,89`
    pub thousands: bool,
    pub decimals: Option<usize>,
    pub style: Style,
}

/// Reads `[<>^][0][ancho][miles][.decimales][%|x|b]`.
pub fn parse(text: &str) -> Option<Format> {
    let mut out = Format::default();
    let mut rest = text;
    for (mark, align) in [('<', Align::Left), ('>', Align::Right), ('^', Align::Center)] {
        if let Some(r) = rest.strip_prefix(mark) {
            out.align = align;
            rest = r;
            break;
        }
    }
    let number = |rest: &mut &str| -> Option<usize> {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (n, r) = rest.split_at(digits);
        *rest = r;
        n.parse().ok().filter(|n| *n <= 1000)
    };
    if rest.starts_with(|c: char| c.is_ascii_digit()) {
        out.zeros = rest.starts_with('0') && rest.len() > 1;
        out.width = number(&mut rest)?;
    }
    if let Some(r) = rest.strip_prefix("miles") {
        out.thousands = true;
        rest = r;
    }
    if let Some(r) = rest.strip_prefix('.') {
        rest = r;
        out.decimals = Some(number(&mut rest).filter(|n| *n <= 100)?);
    }
    out.style = match rest {
        "" => Style::Plain,
        "%" => Style::Percent,
        "x" => Style::Hex,
        "b" => Style::Binary,
        _ => return None,
    };
    let radix = matches!(out.style, Style::Hex | Style::Binary);
    (!text.is_empty() && !(radix && (out.thousands || out.decimals.is_some()))).then_some(out)
}

pub fn is_valid(text: &str) -> bool {
    parse(text).is_some()
}

impl Format {
    pub fn number(&self, value: f64, int: Option<i64>) -> String {
        let plain = match (self.style, int) {
            (Style::Hex, Some(n)) => format!("{:x}", n),
            (Style::Binary, Some(n)) => format!("{:b}", n),
            (Style::Percent, _) => self.decimal(value * 100.0, None) + "%",
            _ => self.decimal(value, int),
        };
        self.pad(plain, Align::Right)
    }

    fn decimal(&self, value: f64, int: Option<i64>) -> String {
        let text = match (self.decimals, int) {
            // An integer keeps every digit, also beyond what a float can hold.
            (None | Some(0), Some(n)) => n.to_string(),
            (Some(d), Some(n)) => format!("{}.{}", n, "0".repeat(d)),
            (Some(d), None) => format!("{:.*}", d, value),
            (None, None) if self.style == Style::Percent => {
                // 0.07 * 100 is 7.000000000000001.
                let rounded = format!("{:.10}", value);
                rounded.trim_end_matches('0').trim_end_matches('.').to_string()
            }
            (None, None) => value.to_string(),
        };
        if !self.thousands || text.contains(|c: char| c.is_alphabetic()) {
            return text;
        }
        let (sign, digits) = match text.strip_prefix('-') {
            Some(d) => ("-", d),
            None => ("", text.as_str()),
        };
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let mut out = String::from(sign);
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                out.push('.');
            }
            out.push(c);
        }
        if !fraction.is_empty() {
            out.push(',');
            out.push_str(fraction);
        }
        out
    }

    pub fn text(&self, value: &str) -> String {
        self.pad(value.to_string(), Align::Left)
    }

    fn pad(&self, text: String, default: Align) -> String {
        let missing = self.width.saturating_sub(text.chars().count());
        if missing == 0 {
            return text;
        }
        if self.zeros {
            let (sign, digits) = match text.strip_prefix('-') {
                Some(d) => ("-", d),
                None => ("", text.as_str()),
            };
            return format!("{}{}{}", sign, "0".repeat(missing), digits);
        }
        let align = if self.align == Align::Default { default } else { self.align };
        let left = match align {
            Align::Left | Align::Default => 0,
            Align::Right => missing,
            Align::Center => missing / 2,
        };
        format!("{}{}{}", " ".repeat(left), text, " ".repeat(missing - left))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers_and_texts() {
        let f = |spec: &str, v: f64| parse(spec).expect(spec).number(v, None);
        let i = |spec: &str, v: i64| parse(spec).expect(spec).number(v as f64, Some(v));
        assert_eq!(f(".2", 1234.567), "1234.57");
        assert_eq!(f("miles.2", -1234567.891), "-1.234.567,89");
        assert_eq!(i("miles", 1234567), "1.234.567");
        assert_eq!(i("miles", 123), "123");
        assert_eq!(i(".2", 5), "5.00");
        assert_eq!(i("05", -42), "-0042");
        assert_eq!(i("6", 42), "    42");
        assert_eq!(i("<6", 42), "42    ");
        assert_eq!(f(".1%", 0.256), "25.6%");
        assert_eq!(f("%", 0.07), "7%");
        assert_eq!(i("x", 255), "ff");
        assert_eq!(i("08b", 5), "00000101");
        assert_eq!(parse("^7").unwrap().text("ñu"), "  ñu   ");
        assert_eq!(i("miles", i64::MIN), "-9.223.372.036.854.775.808");
        for bad in ["", "abc", ".", "miles.x", "5000", ".2x", "."] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
