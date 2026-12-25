//! Tensors in files, in the public `safetensors` format: a number of 8 bytes with the length
//! of the header, the header in JSON and the numbers one after another. Nothing in such a
//! file can be executed.

use super::data::{count_of, room, Data, Kind, Real, Res, Tensor};
use crate::stdlib::{parse_json, quote_json, replace_file_with};
use crate::value::Value;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::Arc;
use umbrix_ast::Span;

/// The same limit as the original library.
const LONGEST_HEADER: u64 = 100_000_000;
/// Numbers read at once.
const PIECE: usize = 8192;

pub type Named = Vec<(String, Arc<Tensor>)>;

/// Saves the tensors and some texts about them.
pub fn save(path: &str, tensors: &Named, notes: &[(String, String)]) -> Res<()> {
    let mut header = String::from("{");
    if !notes.is_empty() {
        header.push_str("\"__metadata__\":{");
        for (i, (name, text)) in notes.iter().enumerate() {
            if i > 0 {
                header.push(',');
            }
            quote_json(name, &mut header);
            header.push(':');
            quote_json(text, &mut header);
        }
        header.push('}');
    }
    // The widest numbers first, so every tensor starts at a multiple of its size.
    let mut order: Vec<&(String, Arc<Tensor>)> = tensors.iter().collect();
    order.sort_by_key(|(_, t)| t.kind() != Kind::F64);
    let mut start = 0;
    for (name, tensor) in &order {
        if name == "__metadata__" {
            return Err("Un tensor no puede llamarse '__metadata__'".into());
        }
        if header.len() > 1 {
            header.push(',');
        }
        quote_json(name, &mut header);
        let (kind, size) = match tensor.kind() {
            Kind::F32 => ("F32", 4),
            Kind::F64 => ("F64", 8),
        };
        let shape: Vec<String> = tensor.shape().iter().map(usize::to_string).collect();
        let end = start + tensor.len() * size;
        header.push_str(&format!(
            ":{{\"dtype\":\"{}\",\"shape\":[{}],\"data_offsets\":[{},{}]}}",
            kind,
            shape.join(","),
            start,
            end
        ));
        start = end;
    }
    header.push('}');
    while !header.len().is_multiple_of(8) {
        header.push(' ');
    }
    if header.len() as u64 > LONGEST_HEADER {
        return Err("Los nombres y datos del modelo ocupan demasiado: quedan fuera del límite del formato".into());
    }
    replace_file_with(Path::new(path), |file| {
        let mut out = BufWriter::with_capacity(1 << 18, file);
        out.write_all(&(header.len() as u64).to_le_bytes())?;
        out.write_all(header.as_bytes())?;
        for (_, tensor) in &order {
            match tensor.kind() {
                Kind::F32 => {
                    for v in tensor.items::<f32>() {
                        out.write_all(&v.to_le_bytes())?;
                    }
                }
                Kind::F64 => {
                    for v in tensor.items::<f64>() {
                        out.write_all(&v.to_le_bytes())?;
                    }
                }
            }
        }
        out.flush()
    })
    .map_err(|e| format!("No se pudo guardar en '{}': {}", path, e))
}

/// How a kind of number of the format becomes one of ours.
struct Stored {
    size: usize,
    kind: Kind,
    read: fn(&[u8]) -> Option<f64>,
}

fn stored(name: &str) -> Option<Stored> {
    macro_rules! exact {
        ($t:ty, $size:literal, $kind:ident) => {
            Stored {
                size: $size,
                kind: Kind::$kind,
                read: |b| Some(<$t>::from_le_bytes(b.try_into().ok()?) as f64),
            }
        };
    }
    /// Integers this long may not fit exactly in a float.
    macro_rules! long {
        ($t:ty) => {
            Stored {
                size: 8,
                kind: Kind::F64,
                read: |b| {
                    let v = <$t>::from_le_bytes(b.try_into().ok()?);
                    let float = v as f64;
                    (float.abs() <= 9_007_199_254_740_992.0).then_some(float)
                },
            }
        };
    }
    Some(match name {
        "F64" => exact!(f64, 8, F64),
        "F32" => exact!(f32, 4, F32),
        "F16" => Stored {
            size: 2,
            kind: Kind::F32,
            read: |b| Some(half(u16::from_le_bytes(b.try_into().ok()?))),
        },
        "BF16" => Stored {
            size: 2,
            kind: Kind::F32,
            read: |b| {
                let bits = u16::from_le_bytes(b.try_into().ok()?);
                Some(f32::from_bits((bits as u32) << 16) as f64)
            },
        },
        "I64" => long!(i64),
        "U64" => long!(u64),
        "I32" => exact!(i32, 4, F64),
        "U32" => exact!(u32, 4, F64),
        "I16" => exact!(i16, 2, F32),
        "U16" => exact!(u16, 2, F32),
        "I8" => exact!(i8, 1, F32),
        "U8" => exact!(u8, 1, F32),
        "BOOL" => Stored {
            size: 1,
            kind: Kind::F32,
            read: |b| Some(if b == [0] { 0.0 } else { 1.0 }),
        },
        _ => return None,
    })
}

/// The number of 16 bits of IEEE 754.
fn half(bits: u16) -> f64 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let exponent = (bits >> 10 & 31) as i32;
    let fraction = (bits & 1023) as f64;
    sign * match exponent {
        0 => fraction * 2f64.powi(-24),
        31 if fraction == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1024.0 + fraction) * 2f64.powi(exponent - 25),
    }
}

/// The tensors of a file, in the order they have in it, and the texts about them.
pub fn load(path: &str) -> Res<(Named, Vec<(String, String)>)> {
    let wrong = |what: &str| format!("'{}' no es un archivo safetensors válido: {}", path, what);
    let failed = |e: std::io::Error| format!("No se pudo leer '{}': {}", path, e);
    let file = File::open(path).map_err(failed)?;
    let whole = file.metadata().map_err(failed)?;
    if !whole.is_file() {
        return Err(wrong("no es un archivo"));
    }
    let mut file = BufReader::with_capacity(1 << 18, file);
    let mut size = [0; 8];
    file.read_exact(&mut size).map_err(|_| wrong("está vacío o cortado"))?;
    let size = u64::from_le_bytes(size);
    let numbers = whole.len().checked_sub(8).and_then(|n| n.checked_sub(size));
    let (Some(numbers), true) = (numbers, size <= LONGEST_HEADER) else {
        return Err(wrong("la cabecera es más larga que el archivo o que lo permitido"));
    };
    let mut header = vec![0; size as usize];
    file.read_exact(&mut header).map_err(failed)?;
    let header = String::from_utf8(header).map_err(|_| wrong("la cabecera no es texto"))?;
    if !header.starts_with('{') {
        return Err(wrong("la cabecera no empieza con '{'"));
    }
    let header = parse_json(&header, Span::default()).map_err(|e| wrong(&e.message))?;
    let Value::Map(header) = header else {
        return Err(wrong("la cabecera no es un mapa"));
    };
    let mut notes = Vec::new();
    let mut entries = Vec::new();
    for (name, entry) in header.borrow().iter() {
        let Value::Map(entry) = entry else {
            return Err(wrong(&format!("no se entiende '{}'", name)));
        };
        let entry = entry.borrow();
        if &**name == "__metadata__" {
            for (key, text) in entry.iter() {
                let Value::Text(text) = text else {
                    return Err(wrong("los datos de '__metadata__' deben ser textos"));
                };
                notes.push((key.to_string(), text.to_string()));
            }
            continue;
        }
        let sizes = |key: &str| -> Option<Vec<usize>> {
            let Some(Value::List(list)) = entry.get(key) else {
                return None;
            };
            let list = list.borrow();
            let sizes = list.iter().map(|v| match v {
                Value::Int(n) => usize::try_from(*n).ok(),
                _ => None,
            });
            sizes.collect()
        };
        let read = (|| {
            let kind = match entry.get("dtype") {
                Some(Value::Text(t)) => t.to_string(),
                _ => return None,
            };
            let [start, end] = sizes("data_offsets")?[..] else {
                return None;
            };
            Some((kind, sizes("shape")?, start, end))
        })();
        let Some((kind, shape, start, end)) = read else {
            return Err(wrong(&format!("faltan datos del tensor '{}'", name)));
        };
        let Some(kind) = stored(&kind) else {
            return Err(format!(
                "El tensor '{}' usa números '{}', que Umbrix no sabe leer",
                name, kind
            ));
        };
        let count = count_of(&shape)?;
        if count.checked_mul(kind.size) != end.checked_sub(start) {
            return Err(wrong(&format!("la forma de '{}' no calza con su tamaño", name)));
        }
        entries.push((start, end, name.to_string(), shape, count, kind));
    }
    // Together they must cover the file exactly: no holes, no overlaps, nothing hidden.
    entries.sort_by_key(|e| (e.0, e.1));
    let mut at = 0;
    for (start, end, name, ..) in &entries {
        if *start != at {
            return Err(wrong(&format!("los datos de '{}' no siguen a los anteriores", name)));
        }
        at = *end;
    }
    if at as u64 != numbers {
        return Err(wrong("sobran o faltan datos al final"));
    }
    let mut out = Named::with_capacity(entries.len());
    for (_, _, name, shape, count, kind) in entries {
        let data = match kind.kind {
            Kind::F32 => read_numbers::<f32>(&mut file, count, &kind),
            Kind::F64 => read_numbers::<f64>(&mut file, count, &kind),
        };
        let data = data.map_err(|e| format!("El tensor '{}' de '{}': {}", name, path, e))?;
        out.push((name, Arc::new(Tensor::from_data(shape, data))));
    }
    Ok((out, notes))
}

fn read_numbers<T: Real>(file: &mut impl Read, count: usize, kind: &Stored) -> Res<Data> {
    let mut out = room::<T>(count)?;
    let mut bytes = vec![0; PIECE * kind.size];
    while out.len() < count {
        let part = &mut bytes[..PIECE.min(count - out.len()) * kind.size];
        file.read_exact(part).map_err(|e| e.to_string())?;
        for b in part.chunks_exact(kind.size) {
            let v = (kind.read)(b).ok_or("tiene un entero tan grande que perdería exactitud")?;
            out.push(T::of(v));
        }
    }
    Ok(T::store(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_precision_numbers() {
        let cases = [
            (0x3c00, 1.0),
            (0xc000, -2.0),
            (0x3555, 0.333251953125),
            (0x7bff, 65504.0),
            (0x0001, 5.960464477539063e-8),
            (0x7c00, f64::INFINITY),
            (0x8000, 0.0),
        ];
        for (bits, value) in cases {
            assert_eq!(half(bits), value);
        }
        assert!(half(0x7e00).is_nan());
    }

    #[test]
    fn damaged_files_are_errors() {
        let dir = std::env::temp_dir().join(format!("umbrix-tensores-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ñandú y espacios.safetensors");
        let path = path.to_str().unwrap();
        let x = Arc::new(Tensor::new(vec![2, 2], vec![1f32, 2.0, 3.0, 4.0]));
        let y = Arc::new(Tensor::new(vec![1], vec![0.1f64]));
        let empty = Arc::new(Tensor::new(vec![0, 3], Vec::<f32>::new()));
        let all = vec![("x".into(), x), ("y \"á\"".into(), y), ("nada".into(), empty)];
        save(path, &all, &[("autor".into(), "Ana\n".into())]).unwrap();
        let (tensors, notes) = load(path).unwrap();
        assert_eq!(notes, [("autor".to_string(), "Ana\n".to_string())]);
        assert_eq!(tensors.len(), 3);
        for (name, t) in &all {
            let back = &tensors.iter().find(|(n, _)| n == name).unwrap().1;
            assert!(back.equals(t) && back.kind() == t.kind());
        }
        let good = std::fs::read(path).unwrap();
        // Cut anywhere, it must be an error and never a crash.
        for end in 0..good.len() {
            std::fs::write(path, &good[..end]).unwrap();
            assert!(load(path).is_err(), "{end}");
        }
        let write = |header: &str, data: &[u8]| {
            let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
            bytes.extend_from_slice(header.as_bytes());
            bytes.extend_from_slice(data);
            std::fs::write(path, bytes).unwrap();
        };
        let one = |shape: &str, places: &str| {
            format!("{{\"a\":{{\"dtype\":\"F32\",\"shape\":{shape},\"data_offsets\":{places}}}}}")
        };
        write(&one("[1]", "[0,4]"), &[0; 4]);
        assert!(load(path).is_ok());
        for (header, data) in [
            (one("[1]", "[0,4]"), 5),
            (one("[1]", "[4,8]"), 8),
            (one("[2]", "[0,4]"), 4),
            (one("[1]", "[4,0]"), 4),
            (one("[-1]", "[0,4]"), 4),
            (one("[9223372036854775807,9223372036854775807]", "[0,4]"), 4),
            (one("[1,1,1,1,1,1,1,1,1]", "[0,4]"), 4),
            (one("[1]", "[0]"), 4),
            (one("[1]", "[0,4]").replace("F32", "X9"), 4),
            ("[]".into(), 0),
            ("{\"a\":3}".into(), 0),
            ("{\"__metadata__\":{\"a\":1}}".into(), 0),
            (" {}".into(), 0),
            ("{".into(), 0),
        ] {
            write(&header, &vec![0; data]);
            assert!(load(path).is_err(), "{header}");
        }
        std::fs::write(path, u64::MAX.to_le_bytes()).unwrap();
        assert!(load(path).is_err());
        assert!(load(dir.to_str().unwrap()).is_err());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
