//! The `bytes` module: binary data as a compact value, its encodings and its compression.
//!
//! Everything that receives binary data also takes a list of `int`, which is what
//! `fs.read_bytes` gives.

use crate::compress::{self, Wrapper};
use crate::native_crypto;
use crate::value::Value;
use std::cell::{Ref, RefCell};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Deref;
use std::rc::Rc;

/// What `bytes.descomprimir` may produce when nobody says otherwise.
const DEFAULT_LIMIT: i64 = 100 * 1024 * 1024;
/// The largest value `bytes.nuevo` makes: 1 GB.
const MAX_NEW: i64 = 1 << 30;

/// Bytes seen from a value: borrowed if they already are bytes.
pub(crate) enum Seen<'a> {
    Shared(Ref<'a, Vec<u8>>),
    Own(Vec<u8>),
}

impl Deref for Seen<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Shared(r) => r,
            Self::Own(v) => v,
        }
    }
}

fn byte(v: &Value) -> Result<u8, String> {
    match v {
        Value::Int(n) => u8::try_from(*n).map_err(|_| format!("Un byte va de 0 a 255, no {}", n)),
        other => Err(format!("Un byte es un 'int', no '{}'", other.type_name())),
    }
}

/// The bytes of a value of type `bytes` or of a list of `int`.
pub(crate) fn seen<'a>(v: &'a Value, who: &str) -> Result<Seen<'a>, String> {
    match v {
        Value::Bytes(b) => Ok(Seen::Shared(b.borrow())),
        Value::List(l) => l
            .borrow()
            .iter()
            .map(byte)
            .collect::<Result<_, _>>()
            .map(Seen::Own)
            .map_err(|e| format!("{}(): {}", who, e)),
        Value::Text(_) => Err(format!(
            "{}() espera bytes, no un texto: conviértelo con bytes.de_texto(texto)",
            who
        )),
        other => Err(format!("{}() espera bytes, no '{}'", who, other.type_name())),
    }
}

/// Like `seen`, and a text is its UTF-8 bytes.
fn loose<'a>(v: &'a Value, who: &str) -> Result<Seen<'a>, String> {
    match v {
        Value::Text(s) => Ok(Seen::Own(s.as_bytes().to_vec())),
        _ => seen(v, who),
    }
}

pub(crate) fn new(data: Vec<u8>) -> Value {
    Value::Bytes(Rc::new(RefCell::new(data)))
}

/// How a value of bytes is shown: its size and how it starts.
pub(crate) fn preview(data: &[u8]) -> String {
    let start: Vec<String> = data.iter().take(16).map(|b| format!("{:02x}", b)).collect();
    let more = if data.len() > 16 { " ..." } else { "" };
    let space = if data.is_empty() { "" } else { ": " };
    format!("<bytes {}{}{}{}>", data.len(), space, start.join(" "), more)
}

/// Changes one byte. The error says what is wrong with the value.
pub(crate) fn checked_byte(v: &Value) -> Result<u8, String> {
    byte(v)
}

// ---------- Text encodings ----------

/// What Windows-1252 has from 0x80 to 0x9f; the rest is Latin-1. A zero is not used.
const WINDOWS_1252: [u16; 32] = [
    0x20ac, 0, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017d, 0, 0, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc,
    0x2122, 0x0161, 0x203a, 0x0153, 0, 0x017e, 0x0178,
];

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Utf8,
    Utf16 { big: bool, mark: bool },
    Latin1,
    Windows1252,
}

fn encoding(name: &str) -> Result<Encoding, String> {
    let plain: String = name
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .collect();
    Ok(match plain.as_str() {
        "utf8" | "ascii" | "usascii" => Encoding::Utf8,
        "utf16" => Encoding::Utf16 { big: false, mark: true },
        "utf16le" => Encoding::Utf16 { big: false, mark: false },
        "utf16be" => Encoding::Utf16 { big: true, mark: false },
        "latin1" | "iso88591" => Encoding::Latin1,
        "windows1252" | "cp1252" | "ansi" => Encoding::Windows1252,
        _ => {
            return Err(format!(
                "Codificación desconocida '{}': usa \"utf-8\", \"utf-16\", \"utf-16le\", \"utf-16be\", \"latin-1\" o \"windows-1252\"",
                name
            ))
        }
    })
}

fn encode(text: &str, name: &str) -> Result<Vec<u8>, String> {
    let kind = encoding(name)?;
    Ok(match kind {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf16 { big, mark } => {
            let start = mark.then_some(0xfeffu16);
            start
                .into_iter()
                .chain(text.encode_utf16())
                .flat_map(|u| if big { u.to_be_bytes() } else { u.to_le_bytes() })
                .collect()
        }
        Encoding::Latin1 | Encoding::Windows1252 => text
            .chars()
            .map(|c| {
                let n = c as u32;
                if kind == Encoding::Windows1252 && (0x80..=0xffff).contains(&n) {
                    if let Some(i) = WINDOWS_1252.iter().position(|w| u32::from(*w) == n) {
                        return Ok(0x80 + i as u8);
                    }
                    if n < 0xa0 {
                        return Err(c);
                    }
                }
                u8::try_from(n).map_err(|_| c)
            })
            .collect::<Result<_, char>>()
            .map_err(|c| format!("La letra '{}' no existe en {}: usa \"utf-8\"", c, name))?,
    })
}

fn decode(data: &[u8], name: &str) -> Result<String, String> {
    match encoding(name)? {
        Encoding::Utf8 => match std::str::from_utf8(data) {
            Ok(s) => Ok(s.strip_prefix('\u{feff}').unwrap_or(s).to_string()),
            Err(e) => Err(format!(
                "Estos bytes no son texto UTF-8 (falla en la posición {}). Mira cuál es con bytes.codificacion(datos)",
                e.valid_up_to()
            )),
        },
        Encoding::Utf16 { mut big, mark } => {
            let mut data = data;
            match data {
                [0xfe, 0xff, rest @ ..] if big || mark => (big, data) = (true, rest),
                [0xff, 0xfe, rest @ ..] if !big || mark => (big, data) = (false, rest),
                _ => {}
            }
            if !data.len().is_multiple_of(2) {
                return Err("Un texto UTF-16 tiene una cantidad par de bytes".into());
            }
            let units = data.as_chunks::<2>().0.iter().map(|p| {
                if big {
                    u16::from_be_bytes([p[0], p[1]])
                } else {
                    u16::from_le_bytes([p[0], p[1]])
                }
            });
            char::decode_utf16(units)
                .collect::<Result<_, _>>()
                .map_err(|_| "Estos bytes no son texto UTF-16".to_string())
        }
        Encoding::Latin1 => Ok(data.iter().map(|b| char::from(*b)).collect()),
        // Like browsers do, a byte without a letter keeps its number.
        Encoding::Windows1252 => Ok(data
            .iter()
            .map(|b| match b {
                0x80..=0x9f => match WINDOWS_1252[(b - 0x80) as usize] {
                    0 => char::from(*b),
                    n => char::from_u32(u32::from(n)).unwrap_or('\u{fffd}'),
                },
                _ => char::from(*b),
            })
            .collect()),
    }
}

/// The most likely encoding of a text, from its marks and its bytes.
fn guess(data: &[u8]) -> &'static str {
    match data {
        [0xef, 0xbb, 0xbf, ..] => return "utf-8",
        [0xff, 0xfe, ..] => return "utf-16le",
        [0xfe, 0xff, ..] => return "utf-16be",
        _ => {}
    }
    // Western texts in UTF-16 have a zero in every other byte.
    let sample = &data[..data.len().min(4096) & !1];
    if sample.len() >= 4 {
        let zeros = |at: usize| sample.iter().skip(at).step_by(2).filter(|b| **b == 0).count();
        let (even, odd, half) = (zeros(0), zeros(1), sample.len() / 2);
        if odd * 10 >= half * 7 && even * 10 < half {
            return "utf-16le";
        }
        if even * 10 >= half * 7 && odd * 10 < half {
            return "utf-16be";
        }
    }
    match std::str::from_utf8(data) {
        Ok(_) => "utf-8",
        // The data may be a piece that cuts a letter in two.
        Err(e) if e.error_len().is_none() && e.valid_up_to() > 0 => "utf-8",
        Err(_) => "windows-1252",
    }
}

// ---------- Hexadecimal, Base64 and Base32 ----------

fn from_hex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_digit(16).map(|d| d as u8).ok_or(c))
        .collect::<Result<_, _>>()
        .map_err(|c| format!("'{}' no es una cifra hexadecimal", c))?;
    if !digits.len().is_multiple_of(2) {
        return Err("Cada byte son dos cifras hexadecimales: falta una".into());
    }
    Ok(digits.as_chunks::<2>().0.iter().map(|p| p[0] << 4 | p[1]).collect())
}

/// Writes groups of `bits` bits with an alphabet.
fn to_base(data: &[u8], alphabet: &[u8], bits: u32, group: usize) -> String {
    let mut out = String::with_capacity(data.len() * 8 / bits as usize + group);
    let (mut buffer, mut have) = (0u32, 0);
    for b in data {
        buffer = buffer << 8 | u32::from(*b);
        have += 8;
        while have >= bits {
            have -= bits;
            out.push(alphabet[(buffer >> have) as usize & (alphabet.len() - 1)] as char);
        }
        buffer &= (1 << have) - 1;
    }
    if have > 0 {
        out.push(alphabet[(buffer << (bits - have)) as usize & (alphabet.len() - 1)] as char);
    }
    while group > 0 && !out.len().is_multiple_of(group) {
        out.push('=');
    }
    out
}

fn from_base(text: &str, bits: u32, name: &str, value: impl Fn(u8) -> Option<u32>) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * bits as usize / 8);
    let (mut buffer, mut have) = (0u32, 0);
    let mut ended = false;
    for c in text.chars().filter(|c| !c.is_whitespace()) {
        if c == '=' {
            ended = true;
            continue;
        }
        let v = u8::try_from(c)
            .ok()
            .filter(|_| !ended)
            .and_then(&value)
            .ok_or_else(|| format!("'{}' no puede ir ahí en un texto {}", c, name))?;
        buffer = buffer << bits | v;
        have += bits;
        if have >= 8 {
            have -= 8;
            out.push((buffer >> have) as u8);
        }
        buffer &= (1 << have) - 1;
    }
    // What is left over must be less than one letter, and zeros.
    if have >= bits || buffer != 0 {
        return Err(format!("El texto {} está incompleto", name));
    }
    Ok(out)
}

const BASE64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const BASE64_URL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const BASE32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub(crate) fn to_base64(data: &[u8]) -> String {
    to_base(data, BASE64, 6, 4)
}

fn base64_value(c: u8) -> Option<u32> {
    Some(u32::from(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return None,
    }))
}

fn base32_value(c: u8) -> Option<u32> {
    let c = c.to_ascii_uppercase();
    BASE32.iter().position(|x| *x == c).map(|i| i as u32)
}

// ---------- The module ----------

fn size(n: i64) -> Result<usize, String> {
    match n {
        1..=8 => Ok(n as usize),
        _ => Err(format!("Un entero ocupa entre 1 y 8 bytes, no {}", n)),
    }
}

fn place(at: i64, size: usize, len: usize) -> Result<usize, String> {
    usize::try_from(at)
        .ok()
        .filter(|at| at.checked_add(size).is_some_and(|end| end <= len))
        .ok_or_else(|| {
            format!("No hay {} byte(s) en la posición {}: son {} en total", size, at, len)
        })
}

/// The bytes of a number, if it fits as signed or as unsigned.
fn int_bytes(v: i64, size: usize, big: bool) -> Result<Vec<u8>, String> {
    if size < 8 {
        let bits = size * 8;
        if v >= 1i64 << bits || v < -(1i64 << (bits - 1)) {
            return Err(format!("{} no cabe en {} byte(s)", v, size));
        }
    }
    let mut out = v.to_le_bytes()[..size].to_vec();
    if big {
        out.reverse();
    }
    Ok(out)
}

fn read_int(data: &[u8], big: bool, signed: bool) -> i64 {
    let mut v = 0u64;
    let mut add = |b: &u8| v = v << 8 | u64::from(*b);
    if big {
        data.iter().for_each(&mut add);
    } else {
        data.iter().rev().for_each(&mut add);
    }
    let unused = 64 - data.len() as u32 * 8;
    if signed && unused > 0 {
        ((v << unused) as i64) >> unused
    } else {
        v as i64
    }
}

fn float_bytes(v: f64, size: i64, big: bool) -> Result<Vec<u8>, String> {
    let mut out = match size {
        4 => (v as f32).to_le_bytes().to_vec(),
        8 => v.to_le_bytes().to_vec(),
        _ => return Err("Un decimal ocupa 4 u 8 bytes".into()),
    };
    if big {
        out.reverse();
    }
    Ok(out)
}

fn wrapper(name: Option<&Value>) -> Result<Option<Wrapper>, String> {
    Ok(match name {
        None => None,
        Some(Value::Text(t)) => match t.as_str() {
            "zlib" => Some(Wrapper::Zlib),
            "gzip" => Some(Wrapper::Gzip),
            "deflate" => Some(Wrapper::Raw),
            "" | "auto" => None,
            other => {
                return Err(format!(
                    "Compresión desconocida '{}': usa \"zlib\", \"gzip\" o \"deflate\"",
                    other
                ))
            }
        },
        Some(other) => {
            return Err(format!("El nombre de la compresión es un texto, no '{}'", other.type_name()))
        }
    })
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::Float(n) => Some(*n),
        _ => None,
    }
}

fn find(data: &[u8], what: &[u8], from: usize) -> i64 {
    if what.is_empty() || from >= data.len() {
        return if what.is_empty() && from <= data.len() { from as i64 } else { -1 };
    }
    let first = what[0];
    let mut at = from;
    while let Some(step) = data[at..].iter().position(|b| *b == first) {
        at += step;
        if data[at..].starts_with(what) {
            return at as i64;
        }
        at += 1;
    }
    -1
}

fn read_file(path: &str, from: Option<i64>, count: Option<i64>) -> std::io::Result<Vec<u8>> {
    let Some(from) = from else {
        return fs::read(path);
    };
    let mut file = fs::File::open(path)?;
    file.seek(if from < 0 {
        // As with `cortar`, a negative position counts from the end.
        let len = file.metadata()?.len();
        SeekFrom::Start(len.saturating_sub(from.unsigned_abs()))
    } else {
        SeekFrom::Start(from as u64)
    })?;
    let mut out = Vec::new();
    match count {
        Some(n) => file.take(n.max(0) as u64).read_to_end(&mut out)?,
        None => file.read_to_end(&mut out)?,
    };
    Ok(out)
}

fn write_file(path: &str, data: &[u8], append: bool) -> std::io::Result<()> {
    if !append {
        return fs::write(path, data);
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(data))
}

/// Adds to the end of a value of bytes, which may be the same one that is added.
fn extend(target: &Value, more: Vec<u8>) -> Result<Value, String> {
    match target {
        Value::Bytes(b) => {
            b.borrow_mut().extend_from_slice(&more);
            Ok(Value::Void)
        }
        other => Err(format!(
            "Solo se agrega a un valor de tipo 'bytes', no '{}': créalo con bytes.nuevo()",
            other.type_name()
        )),
    }
}

/// Runs a native of the module. Nothing if it is not one of these.
pub fn call(name: &str, args: &[Value]) -> Option<Result<Value, String>> {
    let short = name.strip_prefix("bytes.")?;
    Some(run(short, name, args))
}

fn run(short: &str, name: &str, args: &[Value]) -> Result<Value, String> {
    let flag = |i: usize| matches!(args.get(i), Some(Value::Bool(true)));
    let int = |v: i64| Ok(Value::Int(v));
    let text = |s: String| Ok(Value::text(s));
    match (short, args) {
        ("nuevo", []) => Ok(new(Vec::new())),
        ("nuevo", [Value::Int(n), rest @ ..]) => {
            if !(0..=MAX_NEW).contains(n) {
                return Err(format!("bytes.nuevo() crea entre 0 y {} bytes, no {}", MAX_NEW, n));
            }
            let value = rest.first().map_or(Ok(0), byte)?;
            Ok(new(vec![value; *n as usize]))
        }
        ("de_lista", [v]) => Ok(new(seen(v, name)?.to_vec())),
        ("a_lista", [v]) => Ok(Value::list(
            seen(v, name)?.iter().map(|b| Value::Int(i64::from(*b))).collect(),
        )),
        ("de_texto", [Value::Text(s)]) => Ok(new(s.as_bytes().to_vec())),
        ("de_texto", [Value::Text(s), Value::Text(kind)]) => encode(s, kind).map(new),
        ("a_texto", [v]) => decode(&seen(v, name)?, "utf-8").and_then(text),
        ("a_texto", [v, Value::Text(kind)]) => decode(&seen(v, name)?, kind).and_then(text),
        ("codificacion", [v]) => Ok(Value::text(guess(&seen(v, name)?))),

        ("leer", [Value::Text(path), rest @ ..]) => {
            let number = |i: usize| match rest.get(i) {
                None => Ok(None),
                Some(Value::Int(n)) => Ok(Some(*n)),
                Some(_) => Err("bytes.leer(ruta, desde, cantidad): las posiciones son números enteros".to_string()),
            };
            read_file(path, number(0)?, number(1)?)
                .map(new)
                .map_err(|e| format!("bytes.leer('{}') falló: {}", path, e))
        }
        ("escribir", [Value::Text(path), v, ..]) => {
            write_file(path, &loose(v, name)?, flag(2))
                .map(|_| Value::Void)
                .map_err(|e| format!("bytes.escribir('{}') falló: {}", path, e))
        }

        ("unir", [Value::List(parts)]) => {
            let mut out = Vec::new();
            for part in parts.borrow().iter() {
                out.extend_from_slice(&loose(part, name)?);
            }
            Ok(new(out))
        }
        ("agregar", [target, v]) => {
            let more = loose(v, name)?.to_vec();
            extend(target, more)
        }
        ("agregar_entero", [target, Value::Int(v), Value::Int(n), ..]) => {
            extend(target, int_bytes(*v, size(*n)?, flag(3))?)
        }
        ("agregar_decimal", [target, v, Value::Int(n), ..]) if number(v).is_some() => {
            extend(target, float_bytes(number(v).unwrap_or(0.0), *n, flag(3))?)
        }
        ("entero", [v, Value::Int(at), Value::Int(n), ..]) => {
            let (data, n) = (seen(v, name)?, size(*n)?);
            let at = place(*at, n, data.len())?;
            int(read_int(&data[at..at + n], flag(3), flag(4)))
        }
        ("decimal", [v, Value::Int(at), Value::Int(n), ..]) => {
            if !matches!(n, 4 | 8) {
                return Err("Un decimal ocupa 4 u 8 bytes".into());
            }
            let data = seen(v, name)?;
            let at = place(*at, *n as usize, data.len())?;
            let mut raw = data[at..at + *n as usize].to_vec();
            if flag(3) {
                raw.reverse();
            }
            Ok(Value::Float(match raw.try_into() {
                Ok(eight) => f64::from_le_bytes(eight),
                Err(four) => f64::from(f32::from_le_bytes(four.try_into().expect("four bytes"))),
            }))
        }
        ("poner", [Value::Bytes(target), Value::Int(at), v]) => {
            let block = loose(v, name)?.to_vec();
            let mut target = target.borrow_mut();
            let at = place(*at, block.len(), target.len())?;
            target[at..at + block.len()].copy_from_slice(&block);
            Ok(Value::Void)
        }
        ("poner_entero", [Value::Bytes(target), Value::Int(at), Value::Int(v), Value::Int(n), ..]) => {
            let raw = int_bytes(*v, size(*n)?, flag(4))?;
            let mut target = target.borrow_mut();
            let at = place(*at, raw.len(), target.len())?;
            target[at..at + raw.len()].copy_from_slice(&raw);
            Ok(Value::Void)
        }
        ("buscar", [v, what, rest @ ..]) => {
            let from = match rest.first() {
                Some(Value::Int(n)) => usize::try_from(*n).unwrap_or(0),
                _ => 0,
            };
            int(find(&seen(v, name)?, &loose(what, name)?, from))
        }

        ("hex", [v]) => text(native_crypto::hex(&loose(v, name)?)),
        ("de_hex", [Value::Text(s)]) => from_hex(s).map(new),
        ("base64", [v, ..]) => {
            let data = loose(v, name)?;
            text(if flag(1) {
                to_base(&data, BASE64_URL, 6, 0)
            } else {
                to_base64(&data)
            })
        }
        ("de_base64", [Value::Text(s)]) => from_base(s, 6, "Base64", base64_value).map(new),
        ("base32", [v]) => text(to_base(&loose(v, name)?, BASE32, 5, 8)),
        ("de_base32", [Value::Text(s)]) => from_base(s, 5, "Base32", base32_value).map(new),

        ("crc32" | "adler32", [v, rest @ ..]) => {
            let first = if short == "crc32" { 0 } else { 1 };
            let previous = match rest.first() {
                None => first,
                Some(Value::Int(n)) => {
                    u32::try_from(*n).map_err(|_| "La suma anterior no es válida".to_string())?
                }
                Some(_) => return Err("La suma anterior es un número entero".into()),
            };
            let data = loose(v, name)?;
            int(i64::from(if short == "crc32" {
                compress::crc32(&data, previous)
            } else {
                compress::adler32(&data, previous)
            }))
        }
        ("sha256", [v]) => text(native_crypto::sha256_hex(&loose(v, name)?)),

        ("comprimir", [v, rest @ ..]) => {
            let kind = wrapper(rest.first())?.unwrap_or(Wrapper::Zlib);
            let level = match rest.get(1) {
                None => 6,
                Some(Value::Int(n @ 0..=9)) => *n as usize,
                Some(_) => return Err("El nivel de compresión va de 0 (nada) a 9 (lo máximo)".into()),
            };
            Ok(new(compress::compress(&loose(v, name)?, kind, level)))
        }
        ("descomprimir", [v, rest @ ..]) => {
            let limit = match rest.get(1) {
                None => DEFAULT_LIMIT,
                Some(Value::Int(n)) if *n >= 0 => *n,
                Some(_) => return Err("El máximo de bytes es un número entero desde 0".into()),
            };
            let data = seen(v, name)?;
            let kind = wrapper(rest.first())?.unwrap_or_else(|| compress::detect(&data));
            compress::decompress(&data, kind, limit as usize).map(new)
        }
        _ => Err(usage(short)),
    }
}

/// How to call each one.
fn usage(short: &str) -> String {
    let how = match short {
        "nuevo" => "nuevo(cantidad, valor) recibe números enteros",
        "de_lista" => "de_lista(lista) recibe una lista de números de 0 a 255",
        "a_lista" => "a_lista(datos) recibe bytes",
        "de_texto" => "de_texto(texto, codificacion) recibe textos",
        "a_texto" => "a_texto(datos, codificacion) recibe bytes y un texto",
        "codificacion" => "codificacion(datos) recibe bytes",
        "leer" => "leer(ruta, desde, cantidad) recibe un texto y dos números",
        "escribir" => "escribir(ruta, datos, al_final) recibe una ruta y bytes",
        "unir" => "unir(partes) recibe una lista de bytes o textos",
        "agregar" => "agregar(destino, datos) recibe dos valores de bytes",
        "agregar_entero" => "agregar_entero(destino, valor, tamano, grande) recibe bytes y dos enteros",
        "agregar_decimal" => "agregar_decimal(destino, valor, tamano, grande) recibe bytes, un número y 4 u 8",
        "entero" => "entero(datos, posicion, tamano, grande, con_signo) recibe bytes y dos enteros",
        "decimal" => "decimal(datos, posicion, tamano, grande) recibe bytes, un entero y 4 u 8",
        "poner" => "poner(destino, posicion, datos) recibe bytes, un entero y bytes",
        "poner_entero" => "poner_entero(destino, posicion, valor, tamano, grande) recibe bytes y tres enteros",
        "buscar" => "buscar(datos, que, desde) recibe bytes, lo buscado y un entero",
        "de_hex" | "de_base64" | "de_base32" => return format!("bytes.{}(texto) recibe un texto", short),
        "comprimir" => "comprimir(datos, formato, nivel) recibe bytes, un texto y un entero",
        "descomprimir" => "descomprimir(datos, formato, maximo) recibe bytes, un texto y un entero",
        _ => return format!("bytes.{}(datos) recibe bytes", short),
    };
    format!("bytes.{}", how)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_go_and_come_back() {
        let spanish = "¡Ñandú, pingüino! 100 € — “sí”";
        for kind in ["utf-8", "UTF-16", "utf-16le", "utf_16be", "windows-1252"] {
            let raw = encode(spanish, kind).unwrap();
            assert_eq!(decode(&raw, kind).unwrap(), spanish, "{}", kind);
        }
        assert!(encode(spanish, "latin-1").is_err());
        assert_eq!(encode("ñ", "latin1").unwrap(), [0xf1]);
        assert!(encode("x", "ebcdic").is_err());
        assert!(decode(&[0xc3], "utf-8").is_err());
        assert!(decode(&[0xd8, 0, 0, 1], "utf-16be").is_err());
    }

    #[test]
    fn the_encoding_is_guessed_from_the_bytes() {
        let text = "Peñalolén y Ñuñoa";
        for (kind, name) in [
            ("utf-8", "utf-8"),
            ("utf-16", "utf-16le"),
            ("utf-16le", "utf-16le"),
            ("utf-16be", "utf-16be"),
            ("latin1", "windows-1252"),
        ] {
            assert_eq!(guess(&encode(text, kind).unwrap()), name);
        }
        assert_eq!(guess(b""), "utf-8");
    }

    #[test]
    fn bases_match_the_examples_of_the_standard() {
        for (raw, b64, b32) in [
            ("", "", ""),
            ("f", "Zg==", "MY======"),
            ("fo", "Zm8=", "MZXQ===="),
            ("foobar", "Zm9vYmFy", "MZXW6YTBOI======"),
        ] {
            assert_eq!(to_base64(raw.as_bytes()), b64);
            assert_eq!(to_base(raw.as_bytes(), BASE32, 5, 8), b32);
            assert_eq!(from_base(b64, 6, "Base64", base64_value).unwrap(), raw.as_bytes());
            assert_eq!(from_base(b32, 5, "Base32", base32_value).unwrap(), raw.as_bytes());
        }
        assert!(from_base("Zg==Zg", 6, "Base64", base64_value).is_err());
        assert!(from_base("Z", 6, "Base64", base64_value).is_err());
        assert!(from_hex("0fz").is_err());
        assert!(from_hex("abc").is_err());
    }

    #[test]
    fn numbers_have_both_orders_and_signs() {
        assert_eq!(int_bytes(258, 2, true).unwrap(), [1, 2]);
        assert_eq!(int_bytes(-2, 2, false).unwrap(), [0xfe, 0xff]);
        assert!(int_bytes(70_000, 2, false).is_err());
        assert!(int_bytes(-129, 1, false).is_err());
        assert_eq!(read_int(&[0xfe, 0xff], false, true), -2);
        assert_eq!(read_int(&[0xfe, 0xff], false, false), 65534);
        assert_eq!(read_int(&[0xff; 8], true, true), -1);
    }
}
