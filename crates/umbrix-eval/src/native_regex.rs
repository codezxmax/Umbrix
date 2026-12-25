//! Regular expressions without dependencies: literals, `.`, classes, `\d \w \s \b` and
//! their opposites, groups (also named or not captured), `|`, the quantifiers `* + ? {n,m}`
//! with their lazy forms, anchors and the flags `(?ims)`.
//!
//! The pattern becomes a small program that follows every alternative at the same time, so
//! the time of a search grows with the text and never explodes, whatever the pattern is. The
//! price is that there are no references to groups nor lookaround.

use crate::value::Value;
use crate::value_map::ValueMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Longest compiled pattern. `(a{1000}){1000}` would need a million steps.
const MAX_PROGRAM: usize = 20_000;
const MAX_REPEAT: usize = 1000;
const MAX_DEPTH: usize = 200;
/// Letters that looking for every match may read: these, plus so many times the text. Each
/// match may need to look until the end, and then the next one starts again.
const MAX_READ: usize = 20_000_000;
const MAX_READ_TIMES: usize = 64;

#[derive(Debug, Clone)]
enum Ast {
    Empty,
    One(Atom),
    Assert(Assertion),
    Group(Box<Ast>, Option<usize>),
    Concat(Vec<Ast>),
    Either(Vec<Ast>),
    Repeat {
        what: Box<Ast>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
}

#[derive(Debug, Clone)]
enum Atom {
    Char(char),
    /// `.`, and whether it also takes line breaks.
    Any(bool),
    Class { negated: bool, items: Vec<ClassItem> },
}

#[derive(Debug, Clone, Copy)]
enum ClassItem {
    Range(char, char),
    /// `\d`, `\w` or `\s`; negated for the upper case ones.
    Kind(Kind, bool),
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Digit,
    Word,
    Space,
}

#[derive(Debug, Clone, Copy)]
enum Assertion {
    Start,
    End,
    LineStart,
    LineEnd,
    Boundary(bool),
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl ClassItem {
    fn has(self, c: char) -> bool {
        match self {
            Self::Range(from, to) => (from..=to).contains(&c),
            Self::Kind(kind, negated) => {
                negated
                    != match kind {
                        Kind::Digit => c.is_ascii_digit(),
                        Kind::Word => is_word(c),
                        Kind::Space => c.is_whitespace(),
                    }
            }
        }
    }
}

impl Atom {
    fn matches(&self, c: char, any_case: bool) -> bool {
        let has = |c: char| match self {
            Self::Char(l) => *l == c,
            Self::Any(all) => *all || c != '\n',
            Self::Class { items, .. } => items.iter().any(|i| i.has(c)),
        };
        let found = has(c)
            || (any_case && (c.to_lowercase().any(has) || c.to_uppercase().any(has)));
        found != matches!(self, Self::Class { negated: true, .. })
    }
}

#[derive(Debug)]
enum Inst {
    One(Atom),
    Assert(Assertion),
    /// Tries the first one before the second.
    Split(usize, usize),
    Jump(usize),
    /// Notes the position: 2n and 2n+1 are the ends of group n.
    Save(usize),
    Match,
}

// ---------- Reading a pattern ----------

#[derive(Debug, Clone, Copy, Default)]
struct Flags {
    any_case: bool,
    multi_line: bool,
    dot_all: bool,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    names: Vec<Option<String>>,
    flags: Flags,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn take(&mut self, expected: &str) -> bool {
        let found = expected
            .chars()
            .enumerate()
            .all(|(i, c)| self.chars.get(self.pos + i) == Some(&c));
        if found {
            self.pos += expected.chars().count();
        }
        found
    }

    fn either(&mut self) -> Result<Ast, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("demasiados grupos anidados".into());
        }
        let mut options = vec![self.concat()?];
        while self.take("|") {
            options.push(self.concat()?);
        }
        self.depth -= 1;
        Ok(match options.len() {
            1 => options.remove(0),
            _ => Ast::Either(options),
        })
    }

    fn concat(&mut self) -> Result<Ast, String> {
        let mut parts = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let part = self.piece()?;
            parts.push(self.repeated(part)?);
        }
        Ok(match parts.len() {
            0 => Ast::Empty,
            1 => parts.remove(0),
            _ => Ast::Concat(parts),
        })
    }

    fn piece(&mut self) -> Result<Ast, String> {
        let c = self.chars[self.pos];
        self.pos += 1;
        Ok(match c {
            '^' if self.flags.multi_line => Ast::Assert(Assertion::LineStart),
            '^' => Ast::Assert(Assertion::Start),
            '$' if self.flags.multi_line => Ast::Assert(Assertion::LineEnd),
            '$' => Ast::Assert(Assertion::End),
            '.' => Ast::One(Atom::Any(self.flags.dot_all)),
            '[' => Ast::One(self.class()?),
            '(' => self.group()?,
            '\\' => match self.escape()? {
                Escape::Char(c) => Ast::One(Atom::Char(c)),
                Escape::Item(item) => Ast::One(Atom::Class {
                    negated: false,
                    items: vec![item],
                }),
                Escape::Boundary(yes) => Ast::Assert(Assertion::Boundary(yes)),
            },
            '*' | '+' | '?' => return Err(format!("'{c}' no tiene nada que repetir")),
            other => Ast::One(Atom::Char(other)),
        })
    }

    fn group(&mut self) -> Result<Ast, String> {
        let index = if self.take("?:") {
            None
        } else if self.take("?<") || self.take("?P<") {
            if matches!(self.peek(), Some('=' | '!')) {
                return Err("no se admiten condiciones como (?<=...)".into());
            }
            let mut name = String::new();
            while let Some(c) = self.peek().filter(|c| is_word(*c)) {
                name.push(c);
                self.pos += 1;
            }
            if name.is_empty() || !self.take(">") {
                return Err("nombre de grupo inválido".into());
            }
            if self.names.iter().flatten().any(|n| *n == name) {
                return Err(format!("el grupo '{name}' está repetido"));
            }
            self.names.push(Some(name));
            Some(self.names.len() - 1)
        } else if self.peek() == Some('?') {
            return Err("no se admiten condiciones como (?=...) ni opciones en medio".into());
        } else {
            self.names.push(None);
            Some(self.names.len() - 1)
        };
        let inside = self.either()?;
        if !self.take(")") {
            return Err("falta ')' para cerrar un grupo".into());
        }
        Ok(Ast::Group(Box::new(inside), index))
    }

    fn repeated(&mut self, what: Ast) -> Result<Ast, String> {
        let Some((min, max)) = self.quantifier()? else {
            return Ok(what);
        };
        let lazy = self.take("?");
        if matches!(what, Ast::Assert(_)) {
            return Err("un límite como ^ o \\b no se puede repetir".into());
        }
        let at = self.pos;
        if self.quantifier()?.is_some() {
            let extra: String = self.chars[at..self.pos].iter().collect();
            return Err(format!("sobra '{extra}': ya se dijo cuántas veces se repite"));
        }
        Ok(Ast::Repeat {
            what: Box::new(what),
            min,
            max,
            lazy,
        })
    }

    /// How many times the last piece goes, if it says so.
    fn quantifier(&mut self) -> Result<Option<(usize, Option<usize>)>, String> {
        let counts = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => match self.counts() {
                Some(counts) => counts?,
                // A brace that does not count anything is a plain character.
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        self.pos += 1;
        Ok(Some(counts))
    }

    /// `{3}`, `{3,}` or `{3,5}`. Leaves the position on the closing brace.
    fn counts(&mut self) -> Option<Result<(usize, Option<usize>), String>> {
        let end = self.chars[self.pos..].iter().position(|c| *c == '}')? + self.pos;
        let inside: String = self.chars[self.pos + 1..end].iter().collect();
        let (min, max) = match inside.split_once(',') {
            None => (inside.as_str(), Some(inside.as_str())),
            Some((min, "")) => (min, None),
            Some((min, max)) => (min, Some(max)),
        };
        let number = |s: &str| {
            let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| s.parse().unwrap_or(usize::MAX))
        };
        let min: usize = number(min)?;
        let max: Option<usize> = match max {
            Some(max) => Some(number(max)?),
            None => None,
        };
        self.pos = end;
        Some(if min > MAX_REPEAT || max.is_some_and(|m| m > MAX_REPEAT) {
            Err(format!("se puede repetir hasta {MAX_REPEAT} veces"))
        } else if max.is_some_and(|m| m < min) {
            Err(format!("la repetición {{{inside}}} está al revés"))
        } else {
            Ok((min, max))
        })
    }

    fn escape(&mut self) -> Result<Escape, String> {
        let c = self.peek().ok_or("sobra '\\' al final")?;
        self.pos += 1;
        let kind = |kind| Ok(Escape::Item(ClassItem::Kind(kind, c.is_uppercase())));
        match c {
            'd' | 'D' => kind(Kind::Digit),
            'w' | 'W' => kind(Kind::Word),
            's' | 'S' => kind(Kind::Space),
            'b' | 'B' => Ok(Escape::Boundary(c == 'b')),
            'n' => Ok(Escape::Char('\n')),
            'r' => Ok(Escape::Char('\r')),
            't' => Ok(Escape::Char('\t')),
            '1'..='9' => Err("no se admiten referencias a grupos como \\1".into()),
            c if c.is_ascii_alphanumeric() => Err(format!("escape desconocido '\\{c}'")),
            other => Ok(Escape::Char(other)),
        }
    }

    fn class(&mut self) -> Result<Atom, String> {
        let negated = self.take("^");
        let mut items = Vec::new();
        loop {
            let c = self.peek().ok_or("falta ']' para cerrar una clase")?;
            self.pos += 1;
            let from = match c {
                ']' if items.is_empty() => return Err("una clase '[]' no puede estar vacía".into()),
                ']' => return Ok(Atom::Class { negated, items }),
                '\\' => match self.escape()? {
                    Escape::Char(c) => c,
                    Escape::Item(item) => {
                        items.push(item);
                        continue;
                    }
                    Escape::Boundary(_) => return Err("\\b no va dentro de una clase".into()),
                },
                c => c,
            };
            let is_range = self.peek() == Some('-')
                && self.chars.get(self.pos + 1).is_some_and(|c| *c != ']');
            if !is_range {
                items.push(ClassItem::Range(from, from));
                continue;
            }
            self.pos += 2;
            let to = match self.chars[self.pos - 1] {
                '\\' => match self.escape()? {
                    Escape::Char(c) => c,
                    _ => return Err("un rango va de una letra a otra".into()),
                },
                c => c,
            };
            if from > to {
                return Err(format!("el rango {from}-{to} está al revés"));
            }
            items.push(ClassItem::Range(from, to));
        }
    }
}

enum Escape {
    Char(char),
    Item(ClassItem),
    Boundary(bool),
}

// ---------- Compiling ----------

fn emit(ast: &Ast, out: &mut Vec<Inst>) -> Result<(), String> {
    if out.len() > MAX_PROGRAM {
        return Err("la expresión es demasiado grande".into());
    }
    let split = |lazy: bool, inside: usize, after: usize| {
        if lazy {
            Inst::Split(after, inside)
        } else {
            Inst::Split(inside, after)
        }
    };
    match ast {
        Ast::Empty => {}
        Ast::One(atom) => out.push(Inst::One(atom.clone())),
        Ast::Assert(a) => out.push(Inst::Assert(*a)),
        Ast::Group(inside, None) => emit(inside, out)?,
        Ast::Group(inside, Some(n)) => {
            out.push(Inst::Save(2 * n));
            emit(inside, out)?;
            out.push(Inst::Save(2 * n + 1));
        }
        Ast::Concat(parts) => parts.iter().try_for_each(|p| emit(p, out))?,
        Ast::Either(options) => {
            let mut ends = Vec::new();
            for (i, option) in options.iter().enumerate() {
                let at = out.len();
                let is_last = i + 1 == options.len();
                if !is_last {
                    out.push(Inst::Match);
                }
                emit(option, out)?;
                if !is_last {
                    ends.push(out.len());
                    out.push(Inst::Match);
                    out[at] = Inst::Split(at + 1, out.len());
                }
            }
            let end = out.len();
            for at in ends {
                out[at] = Inst::Jump(end);
            }
        }
        Ast::Repeat {
            what,
            min,
            max,
            lazy,
        } => {
            for _ in 0..*min {
                let before = out.len();
                emit(what, out)?;
                // Repeating nothing is nothing, but doing it a million times takes a while.
                if out.len() == before {
                    break;
                }
            }
            match max {
                None => {
                    let at = out.len();
                    out.push(Inst::Match);
                    emit(what, out)?;
                    out.push(Inst::Jump(at));
                    out[at] = split(*lazy, at + 1, out.len());
                }
                Some(max) => {
                    let mut exits = Vec::new();
                    for _ in *min..*max {
                        exits.push(out.len());
                        out.push(Inst::Match);
                        emit(what, out)?;
                    }
                    let end = out.len();
                    for at in exits {
                        out[at] = split(*lazy, at + 1, end);
                    }
                }
            }
        }
    }
    Ok(())
}

pub struct Regex {
    pattern: String,
    program: Vec<Inst>,
    /// Names of the groups; the first one is the whole match.
    pub names: Vec<Option<String>>,
    any_case: bool,
}

/// Ends of each group, as positions in the text.
pub type Groups = Vec<Option<(usize, usize)>>;

/// Alternatives being followed, in order of preference.
struct Threads {
    /// Instructions waiting for the next character.
    list: Vec<usize>,
    seen: Vec<bool>,
    /// Positions noted by each instruction in the list.
    saved: Vec<Rc<Vec<usize>>>,
}

const NOWHERE: usize = usize::MAX;

impl Threads {
    fn new(size: usize) -> Self {
        Self {
            list: Vec::new(),
            seen: vec![false; size],
            saved: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.list.clear();
        self.saved.clear();
        self.seen.fill(false);
    }
}

impl Regex {
    pub fn new(pattern: &str) -> Result<Self, String> {
        let fail = |e: String| format!("Expresión regular inválida '{pattern}': {e}");
        let mut p = Parser {
            chars: pattern.chars().collect(),
            pos: 0,
            names: vec![None],
            flags: Flags::default(),
            depth: 0,
        };
        // Flags only go at the start, for the whole pattern.
        if p.chars.starts_with(&['(', '?']) {
            let letters: String = p.chars[2..].iter().take_while(|c| **c != ')').collect();
            if !letters.is_empty() && letters.chars().all(|c| "ims".contains(c)) {
                p.pos = letters.len() + 3;
                p.flags = Flags {
                    any_case: letters.contains('i'),
                    multi_line: letters.contains('m'),
                    dot_all: letters.contains('s'),
                };
            }
        }
        let any_case = p.flags.any_case;
        let ast = p.either().map_err(fail)?;
        if p.pos < p.chars.len() {
            return Err(fail("sobra ')'".into()));
        }
        let mut program = Vec::new();
        emit(&Ast::Group(Box::new(ast), Some(0)), &mut program).map_err(fail)?;
        program.push(Inst::Match);
        Ok(Self {
            pattern: pattern.to_string(),
            program,
            names: p.names,
            any_case,
        })
    }

    fn holds(&self, assertion: Assertion, text: &[char], at: usize) -> bool {
        let before = at.checked_sub(1).map(|i| text[i]);
        let after = text.get(at).copied();
        match assertion {
            Assertion::Start => at == 0,
            Assertion::End => after.is_none(),
            Assertion::LineStart => before.is_none_or(|c| c == '\n'),
            Assertion::LineEnd => after.is_none_or(|c| c == '\n'),
            Assertion::Boundary(yes) => {
                (before.is_some_and(is_word) != after.is_some_and(is_word)) == yes
            }
        }
    }

    /// Follows the instructions that take no characters. Uses its own stack: the patterns
    /// may be long.
    fn follow(
        &self,
        threads: &mut Threads,
        start: usize,
        saved: Rc<Vec<usize>>,
        text: &[char],
        at: usize,
    ) {
        let mut pending = vec![(start, saved)];
        while let Some((pc, mut saved)) = pending.pop() {
            if std::mem::replace(&mut threads.seen[pc], true) {
                continue;
            }
            match &self.program[pc] {
                Inst::Jump(to) => pending.push((*to, saved)),
                Inst::Split(first, second) => {
                    pending.push((*second, Rc::clone(&saved)));
                    pending.push((*first, saved));
                }
                Inst::Save(slot) => {
                    Rc::make_mut(&mut saved)[*slot] = at;
                    pending.push((pc + 1, saved));
                }
                Inst::Assert(a) => {
                    if self.holds(*a, text, at) {
                        pending.push((pc + 1, saved));
                    }
                }
                Inst::One(_) | Inst::Match => {
                    threads.list.push(pc);
                    threads.saved.push(saved);
                }
            }
        }
    }

    /// The first match that starts at `from` or later.
    pub fn find_at(&self, text: &[char], from: usize) -> Option<Groups> {
        self.search(text, from).0
    }

    /// The same, with the position of the last letter that it had to read.
    fn search(&self, text: &[char], from: usize) -> (Option<Groups>, usize) {
        let empty = Rc::new(vec![NOWHERE; self.names.len() * 2]);
        // Right after noting the start, what the match must begin with.
        let first = match self.program.get(1) {
            Some(Inst::One(atom)) => Some(atom),
            _ => None,
        };
        let mut now = Threads::new(self.program.len());
        let mut next = Threads::new(self.program.len());
        let mut found: Option<Rc<Vec<usize>>> = None;
        let mut at = from;
        loop {
            if found.is_none() {
                if let (Some(atom), true) = (first, now.list.is_empty()) {
                    // Nothing under way: jump to where a match could begin.
                    let mut rest = text[at..].iter();
                    let Some(skip) = rest.position(|c| atom.matches(*c, self.any_case)) else {
                        return (None, text.len());
                    };
                    if skip > 0 {
                        at += skip;
                        now.clear();
                    }
                }
                self.follow(&mut now, 0, Rc::clone(&empty), text, at);
            }
            if now.list.is_empty() && (found.is_some() || at >= text.len()) {
                break;
            }
            next.clear();
            let c = text.get(at).copied();
            for (pc, saved) in now.list.iter().zip(now.saved.drain(..)) {
                match &self.program[*pc] {
                    Inst::Match => {
                        // The ones that follow were less preferred.
                        found = Some(saved);
                        break;
                    }
                    Inst::One(atom) => {
                        if c.is_some_and(|c| atom.matches(c, self.any_case)) {
                            self.follow(&mut next, pc + 1, saved, text, at + 1);
                        }
                    }
                    _ => unreachable!("only these wait for a character"),
                }
            }
            if at >= text.len() {
                break;
            }
            std::mem::swap(&mut now, &mut next);
            at += 1;
        }
        let groups = found.map(|ends| {
            ends.chunks(2)
                .map(|e| (e[0] != NOWHERE && e[1] != NOWHERE).then_some((e[0], e[1])))
                .collect()
        });
        (groups, at)
    }

    /// Every match, none over another.
    pub fn find_all(&self, text: &[char]) -> Result<Vec<Groups>, String> {
        let mut out = Vec::new();
        let mut from = 0;
        let mut left = MAX_READ + MAX_READ_TIMES * text.len();
        while from <= text.len() {
            let (groups, read) = self.search(text, from);
            let Some(groups) = groups else {
                break;
            };
            left = left.checked_sub(read - from).ok_or_else(|| {
                format!(
                    "La expresión regular '{}' obliga a releer el texto demasiadas veces. Hazla más precisa o busca en partes más cortas",
                    self.pattern
                )
            })?;
            let (start, end) = groups[0].expect("the whole match always exists");
            from = if end > start { end } else { end + 1 };
            out.push(groups);
        }
        Ok(out)
    }
}

/// The compiled form of a pattern. Programs use few of them, many times each.
pub fn compiled(pattern: &str) -> Result<Rc<Regex>, String> {
    thread_local! {
        static READY: RefCell<HashMap<String, Rc<Regex>>> = RefCell::default();
    }
    READY.with_borrow_mut(|ready| {
        if let Some(regex) = ready.get(pattern) {
            return Ok(Rc::clone(regex));
        }
        let regex = Rc::new(Regex::new(pattern)?);
        if ready.len() >= 100 {
            ready.clear();
        }
        ready.insert(pattern.to_string(), Rc::clone(&regex));
        Ok(regex)
    })
}

pub fn regex_is_match(pattern: &str, text: &str) -> Result<bool, String> {
    let chars: Vec<char> = text.chars().collect();
    Ok(compiled(pattern)?.find_at(&chars, 0).is_some())
}

/// The text of each match, or of its first group if the pattern has one.
pub fn regex_find_all(pattern: &str, text: &str) -> Result<Vec<String>, String> {
    let regex = compiled(pattern)?;
    let chars: Vec<char> = text.chars().collect();
    Ok(regex
        .find_all(&chars)?
        .iter()
        .map(|groups| {
            let wanted = groups.get(1).copied().flatten().or(groups[0]);
            wanted.map_or(String::new(), |(from, to)| chars[from..to].iter().collect())
        })
        .collect())
}

pub fn regex_replace_all(pattern: &str, replacement: &str, text: &str) -> Result<String, String> {
    let regex = compiled(pattern)?;
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut from = 0;
    for groups in regex.find_all(&chars)? {
        let (start, end) = groups[0].expect("the whole match always exists");
        out.extend(&chars[from..start]);
        out.push_str(replacement);
        from = end;
    }
    out.extend(&chars[from..]);
    Ok(out)
}

/// What a program sees of a match: its text, where it is and its groups.
fn describe(regex: &Regex, chars: &[char], groups: &Groups) -> Value {
    let text = |ends: Option<(usize, usize)>| match ends {
        Some((from, to)) => Value::text(chars[from..to].iter().collect::<String>()),
        None => Value::Void,
    };
    let (from, to) = groups[0].expect("the whole match always exists");
    let named = regex.names.iter().zip(groups).filter_map(|(name, ends)| {
        let name = name.as_ref()?;
        Some((name.clone(), text(*ends)))
    });
    Value::map(ValueMap::from([
        ("texto", text(groups[0])),
        ("inicio", Value::Int(from as i64)),
        ("fin", Value::Int(to as i64)),
        ("grupos", Value::list(groups[1..].iter().map(|g| text(*g)).collect())),
        ("nombres", Value::map(named.collect())),
    ]))
}

/// The first match from that position on, or `nulo`.
pub fn regex_search(pattern: &str, text: &str, from: i64) -> Result<Value, String> {
    let regex = compiled(pattern)?;
    let chars: Vec<char> = text.chars().collect();
    let from = usize::try_from(from).unwrap_or(0);
    if from > chars.len() {
        return Ok(Value::Void);
    }
    Ok(match regex.find_at(&chars, from) {
        Some(groups) => describe(&regex, &chars, &groups),
        None => Value::Void,
    })
}

pub fn regex_matches(pattern: &str, text: &str) -> Result<Vec<Value>, String> {
    let regex = compiled(pattern)?;
    let chars: Vec<char> = text.chars().collect();
    let found = regex.find_all(&chars)?;
    Ok(found.iter().map(|g| describe(&regex, &chars, g)).collect())
}

/// The pieces between the matches. A match without text does not separate anything.
pub fn regex_split(pattern: &str, text: &str) -> Result<Vec<Value>, String> {
    let chars: Vec<char> = text.chars().collect();
    let piece = |from: usize, to: usize| Value::text(chars[from..to].iter().collect::<String>());
    let mut out = Vec::new();
    let mut last = 0;
    for groups in compiled(pattern)?.find_all(&chars)? {
        let (from, to) = groups[0].expect("the whole match always exists");
        if to > from {
            out.push(piece(last, from));
            last = to;
        }
    }
    out.push(piece(last, chars.len()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(pattern: &str, text: &str) -> Vec<String> {
        regex_find_all(pattern, text).unwrap()
    }

    #[test]
    fn native_regex_matches_finds_and_replaces() {
        assert!(regex_is_match("[0-9]+", "Umbrix 2026").unwrap());
        assert_eq!(all("[0-9]+", "v1 y v20 y v300"), ["1", "20", "300"]);
        assert_eq!(regex_replace_all("[0-9]+", "X", "a1b2").unwrap(), "aXbX");
        assert_eq!(regex_replace_all("x*", "-", "abc").unwrap(), "-a-b-c-");
        assert_eq!(
            all("<title[^>]*>(.*?)</title>", "<html><title>Portal Umbrix</title></html>"),
            ["Portal Umbrix"]
        );
    }

    #[test]
    fn groups_alternatives_and_counts() {
        assert_eq!(all("gato|perro", "un perro y un gato"), ["perro", "gato"]);
        assert_eq!(all("^(?:a|bc)+$", "abca"), ["abca"]);
        assert_eq!(all("(?:ab){2,3}", "ababababab"), ["ababab", "abab"]);
        assert_eq!(all("a{2}", "aaaaa"), ["aa", "aa"]);
        assert_eq!(all("a{2,}?", "aaaaa"), ["aa", "aa"]);
        assert_eq!(all("(a*)*b", "aab"), ["aa"]);
        assert_eq!(all("x{a", "x{a"), ["x{a"]);
        assert_eq!(all("x+{a", "xx{a"), ["xx{a"]);
        // The first alternative wins, not the longest.
        assert_eq!(all("a|ab", "ab"), ["a"]);
        assert_eq!(all(r"[\d.,]+", "$1.234,50 y 3"), ["1.234,50", "3"]);
        assert_eq!(all(r"\bñu\b", "ñu ñus ñu"), ["ñu", "ñu"]);
        assert_eq!(all(r"\W+", "año, 1"), [", "]);
        assert_eq!(all("(?i)ÑANDÚ", "ñandú"), ["ñandú"]);
        assert_eq!(all("(?m)^.$", "a\nbc\nd"), ["a", "d"]);
        assert_eq!(all("a.b", "a\nb"), [] as [&str; 0]);
        assert_eq!(all("(?s)a.b", "a\nb"), ["a\nb"]);
        let regex = Regex::new(r"(?<hora>\d+):(\d+)(:x)?").unwrap();
        assert_eq!(regex.names[1].as_deref(), Some("hora"));
        let text: Vec<char> = "a las 10:30".chars().collect();
        let expected = vec![Some((6, 11)), Some((6, 8)), Some((9, 11)), None];
        assert_eq!(regex.find_at(&text, 0), Some(expected));
    }

    #[test]
    fn mistakes_are_explained() {
        for bad in [
            "(", ")", "[a", "[]", "*a", "a{3,1}", "a{5000}", r"\", r"(a)\1", "(?=a)", "[z-a]", "^*", r"\q", "a**", "a+?+",
            "a{2}{3}", "(a)?*",
        ] {
            let e = Regex::new(bad).err().unwrap_or_else(|| panic!("{bad} se aceptó"));
            assert!(e.starts_with("Expresión regular inválida"), "{e}");
        }
        assert!(Regex::new("((a{1000}){1000}){1000}").is_err());
        assert!(Regex::new(&"(".repeat(10_000)).is_err());
    }

    #[test]
    fn hostile_patterns_take_a_moment() {
        // Each of these takes years, or the whole stack, with the usual technique.
        assert!(!regex_is_match("^(a+)+$", &("a".repeat(5000) + "b")).unwrap());
        assert!(regex_is_match("(.*?)fin", &("x".repeat(200_000) + "fin")).unwrap());
        let nothing = (0..100).fold("(?:)".to_string(), |p, _| format!("(?:{p}{{1000}})"));
        assert!(regex_is_match(&nothing, "x").unwrap());
        assert!(Regex::new(&("a".to_string() + &"+".repeat(1_000_000))).is_err());
        // Each letter is a match, but only the end of the text can say so.
        let e = regex_find_all("a.*b|a", &"a".repeat(20_000)).unwrap_err();
        assert!(e.contains("releer"), "{e}");
        assert_eq!(all("a.*b|a", &"a".repeat(1000)).len(), 1000);
        assert_eq!(all(r"\w+", &"uno ".repeat(200_000)).len(), 200_000);
    }
}
