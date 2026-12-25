//! The `imagen` module: reads and writes pictures, and the operations that go over every
//! point. `std/imagen` builds the rest with them.
//!
//! The points are a value of bytes with four of them each: red, green, blue and opacity.

mod bmp;
mod jpeg;
mod ops;
mod png;

use crate::bytes::{new, seen};
use crate::value::Value;
use crate::value_map::ValueMap;

/// Points a picture may have when nobody says otherwise: 8000 by 8000.
const DEFAULT_LIMIT: i64 = 64_000_000;

pub(crate) struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    /// How a camera was held, as EXIF writes it: 1 is straight.
    orientation: u8,
}

fn damaged(what: &str) -> String {
    format!("La imagen está dañada: {}", what)
}

fn check_size(width: usize, height: usize, limit: usize) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err(damaged("mide cero puntos"));
    }
    if width.saturating_mul(height) > limit {
        return Err(format!(
            "La imagen mide {}x{} y pasa del máximo de {} puntos",
            width, height, limit
        ));
    }
    Ok(())
}

fn format_of(data: &[u8]) -> Result<&'static str, String> {
    let other = match data {
        _ if data.starts_with(&png::SIGNATURE) => return Ok("png"),
        [0xff, 0xd8, 0xff, ..] => return Ok("jpeg"),
        [b'B', b'M', ..] => return Ok("bmp"),
        _ if data.starts_with(b"GIF8") => " (es un GIF)",
        _ if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") => " (es un WebP)",
        _ if data.get(4..8) == Some(b"ftyp") => " (parece un HEIC, AVIF o video)",
        _ if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") => " (es un TIFF)",
        _ => "",
    };
    Err(format!("Umbrix lee imágenes PNG, JPEG y BMP, y esta no es una de ellas{}", other))
}

/// A whole number of points, from an `int` or a `float`.
fn size(v: &Value, what: &str) -> Result<usize, String> {
    let n = number(v)?;
    if !(1.0..=100_000.0).contains(&n) {
        return Err(format!("{} va de 1 a 100000 puntos, no {}", what, n));
    }
    Ok(n as usize)
}

fn number(v: &Value) -> Result<f64, String> {
    match v {
        Value::Int(n) => Ok(*n as f64),
        Value::Float(n) if n.is_finite() => Ok(*n),
        other => Err(format!("Se esperaba un número, no '{}'", other)),
    }
}

fn numbers(v: &Value) -> Result<Vec<f64>, String> {
    match v {
        Value::List(l) => l.borrow().iter().map(number).collect(),
        other => Err(format!("Se esperaba una lista de números, no '{}'", other.type_name())),
    }
}

fn colour(v: &Value) -> Result<[u8; 4], String> {
    let n = numbers(v)?;
    match n.as_slice() {
        [r, g, b, a] => Ok([*r as u8, *g as u8, *b as u8, *a as u8]),
        _ => Err("Un color son cuatro números de 0 a 255: rojo, verde, azul y opacidad".into()),
    }
}

/// Checks that the points match the size.
fn canvas(data: &[u8], w: usize, h: usize) -> Result<(), String> {
    if w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(data.len()) {
        return Err(format!(
            "Una imagen de {}x{} tiene {} bytes, no {}",
            w,
            h,
            w.saturating_mul(h).saturating_mul(4),
            data.len()
        ));
    }
    Ok(())
}

pub fn call(name: &str, args: &[Value]) -> Option<Result<Value, String>> {
    let short = name.strip_prefix("imagen.")?;
    Some(run(short, name, args))
}

fn describe(picture: &[(&str, Value)]) -> Value {
    Value::map(picture.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<ValueMap>())
}

fn run(short: &str, name: &str, args: &[Value]) -> Result<Value, String> {
    let int = |n: usize| Value::Int(n as i64);
    // Most of them start with the points and their size.
    let picture = || -> Result<(crate::bytes::Seen<'_>, usize, usize), String> {
        let [data, w, h, ..] = args else {
            return Err(format!("{}() recibe los puntos, el ancho y el alto", name));
        };
        let (data, w, h) = (seen(data, name)?, size(w, "El ancho")?, size(h, "El alto")?);
        canvas(&data, w, h)?;
        Ok((data, w, h))
    };
    let new_size = |i: usize| -> Result<(usize, usize), String> {
        let (Some(w), Some(h)) = (args.get(i), args.get(i + 1)) else {
            return Err(format!("{}() necesita el ancho y el alto nuevos", name));
        };
        let (w, h) = (size(w, "El ancho")?, size(h, "El alto")?);
        check_size(w, h, 4 * DEFAULT_LIMIT as usize)?;
        Ok((w, h))
    };
    let at = |i: usize| args.get(i).ok_or_else(|| format!("{}(): faltan datos", name));
    match short {
        "info" => {
            let data = seen(at(0)?, name)?;
            let format = format_of(&data)?;
            let (w, h, channels, orientation) = match format {
                "png" => png::info(&data).map(|(w, h, c)| (w, h, c, 1))?,
                "bmp" => bmp::info(&data).map(|(w, h, c)| (w, h, c, 1))?,
                _ => jpeg::info(&data)?,
            };
            Ok(describe(&[
                ("ancho", int(w)),
                ("alto", int(h)),
                ("formato", Value::text(format)),
                ("canales", int(channels)),
                ("orientacion", int(orientation as usize)),
            ]))
        }
        "decodificar" => {
            let limit = match args.get(1) {
                None => DEFAULT_LIMIT,
                Some(Value::Int(n)) if *n > 0 => *n,
                Some(_) => return Err("El máximo de puntos es un número entero".into()),
            } as usize;
            let data = seen(at(0)?, name)?;
            let format = format_of(&data)?;
            let p = match format {
                "png" => png::decode(&data, limit)?,
                "bmp" => bmp::decode(&data, limit)?,
                _ => jpeg::decode(&data, limit)?,
            };
            Ok(describe(&[
                ("ancho", int(p.width)),
                ("alto", int(p.height)),
                ("formato", Value::text(format)),
                ("orientacion", int(p.orientation as usize)),
                ("pixeles", new(p.pixels)),
            ]))
        }
        "codificar" => {
            let (data, w, h) = picture()?;
            let quality = args.get(4).map(number).transpose()?;
            let format = match at(3)? {
                Value::Text(t) => t.to_lowercase(),
                other => return Err(format!("El formato es un texto, no '{}'", other.type_name())),
            };
            match format.as_str() {
                "png" => Ok(new(png::encode(&data, w, h, 6))),
                "bmp" => Ok(new(bmp::encode(&data, w, h))),
                "jpeg" | "jpg" => {
                    // A JPEG has no transparency: what is clear becomes white.
                    let solid = ops::over_white(&data);
                    jpeg::encode(&solid, w, h, quality.unwrap_or(85.0) as usize).map(new)
                }
                _ => Err(format!("Umbrix escribe imágenes en \"png\", \"jpeg\" o \"bmp\", no en \"{}\"", format)),
            }
        }
        "redimensionar" => {
            let ((data, w, h), (w2, h2)) = (picture()?, new_size(3)?);
            let sharp = matches!(args.get(5), Some(Value::Bool(false)));
            Ok(new(if sharp {
                ops::nearest(&data, w, h, w2, h2)
            } else {
                ops::resize(&data, w, h, w2, h2)
            }))
        }
        "recortar" => {
            let (data, w, h) = picture()?;
            let (x, y) = (number(at(3)?)? as i64, number(at(4)?)? as i64);
            let (w2, h2) = new_size(5)?;
            Ok(new(ops::crop(&data, w, h, x, y, w2, h2)))
        }
        "girar" => {
            let (data, w, h) = picture()?;
            let how = number(at(3)?)? as u8;
            if !(1..=8).contains(&how) {
                return Err("imagen.girar() recibe una orientación de 1 a 8".into());
            }
            Ok(new(ops::orient(&data, w, h, how)))
        }
        "rotar" => {
            let ((data, w, h), (w2, h2)) = (picture()?, new_size(4)?);
            Ok(new(ops::rotate(&data, w, h, number(at(3)?)?, w2, h2)))
        }
        "color" => {
            let data = seen(at(0)?, name)?;
            let matrix = numbers(at(1)?)?;
            if matrix.len() != 20 {
                return Err("imagen.color() recibe una matriz de 20 números: 4 filas de 5".into());
            }
            Ok(new(ops::colours(&data, &matrix)))
        }
        "filtro" => {
            let (data, w, h) = picture()?;
            let kernel = numbers(at(3)?)?;
            let side = (1..=15).step_by(2).find(|s| s * s == kernel.len());
            let side = side.ok_or("El filtro es una lista de 9, 25, 49... números, hasta 15x15")?;
            Ok(new(ops::convolve(&data, w, h, &kernel, side)))
        }
        "desenfocar" => {
            let (data, w, h) = picture()?;
            Ok(new(ops::blur(&data, w, h, number(at(3)?)?.clamp(0.0, 1000.0))))
        }
        "poligono" => {
            let Value::Bytes(data) = at(0)? else {
                return Err("imagen.poligono() dibuja sobre un valor de bytes".into());
            };
            let (w, h) = (size(at(1)?, "El ancho")?, size(at(2)?, "El alto")?);
            canvas(&data.borrow(), w, h)?;
            let Value::List(shapes) = at(3)? else {
                return Err("imagen.poligono() recibe una lista de contornos".into());
            };
            // Each outline is [x, y, x, y, ...].
            let shapes: Vec<Vec<f64>> = shapes.borrow().iter().map(numbers).collect::<Result<_, _>>()?;
            let colour = colour(at(4)?)?;
            ops::fill(&mut data.borrow_mut(), w, h, &shapes, colour);
            Ok(Value::Void)
        }
        "pegar" => {
            let Value::Bytes(data) = at(0)? else {
                return Err("imagen.pegar() dibuja sobre un valor de bytes".into());
            };
            let (w, h) = (size(at(1)?, "El ancho")?, size(at(2)?, "El alto")?);
            canvas(&data.borrow(), w, h)?;
            // A copy, because it may be the same picture.
            let other = seen(at(3)?, name)?.to_vec();
            let (w2, h2) = (size(at(4)?, "El ancho")?, size(at(5)?, "El alto")?);
            canvas(&other, w2, h2)?;
            let (x, y) = (number(at(6)?)? as i64, number(at(7)?)? as i64);
            let opacity = args.get(8).map_or(Ok(1.0), number)?.clamp(0.0, 1.0);
            ops::paste(&mut data.borrow_mut(), w, h, &other, w2, h2, (x, y), opacity);
            Ok(Value::Void)
        }
        "canales" => {
            let data = seen(at(0)?, name)?;
            let which = numbers(at(1)?)?;
            if which.is_empty() || which.len() > 4 || which.iter().any(|c| !(0.0..4.0).contains(c)) {
                return Err("imagen.canales() recibe una lista con 0, 1, 2 o 3".into());
            }
            let mut out = Vec::with_capacity(data.len() / 4 * which.len());
            for p in data.as_chunks::<4>().0.iter() {
                out.extend(which.iter().map(|c| p[*c as usize]));
            }
            Ok(new(out))
        }
        _ => Err(format!("Argumentos inválidos para {}()", name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with gradients, a hard edge and, if asked, transparency.
    fn sample(w: usize, h: usize, clear: bool) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let a = if clear { (x * 255 / w) as u8 } else { 255 };
                let edge = if x > w / 2 && y > h / 2 { 200 } else { 20 };
                out.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, edge, a]);
            }
        }
        out
    }

    #[test]
    fn png_and_bmp_come_back_exactly() {
        for (w, h) in [(1, 1), (3, 2), (17, 9), (64, 33)] {
            for clear in [false, true] {
                let data = sample(w, h, clear);
                let p = png::decode(&png::encode(&data, w, h, 6), 1 << 20).unwrap();
                assert!(p.pixels == data && (p.width, p.height) == (w, h));
                let p = bmp::decode(&bmp::encode(&data, w, h), 1 << 20).unwrap();
                assert!(p.pixels == data, "bmp {}x{} {}", w, h, clear);
            }
        }
    }

    #[test]
    fn jpeg_comes_back_almost_the_same() {
        for (w, h) in [(1, 1), (8, 8), (17, 9), (100, 60)] {
            for quality in [80, 95] {
                let data = sample(w, h, false);
                let p = jpeg::decode(&jpeg::encode(&data, w, h, quality).unwrap(), 1 << 20).unwrap();
                assert_eq!((p.width, p.height), (w, h));
                let error: f64 = p
                    .pixels
                    .iter()
                    .zip(&data)
                    .map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs())
                    .sum::<f64>()
                    / data.len() as f64;
                assert!(error < 12.0, "{}x{} {}: {}", w, h, quality, error);
            }
        }
    }

    #[test]
    fn damaged_pictures_are_errors_and_never_panics() {
        let data = sample(40, 30, true);
        let files = [
            png::encode(&data, 40, 30, 6),
            bmp::encode(&data, 40, 30),
            jpeg::encode(&sample(40, 30, false), 40, 30, 80).unwrap(),
        ];
        let mut x = 7u32;
        for file in &files {
            let read = |f: &[u8]| match format_of(f) {
                Ok("png") => png::decode(f, 1 << 20).map(|_| ()),
                Ok("bmp") => bmp::decode(f, 1 << 20).map(|_| ()),
                Ok(_) => jpeg::decode(f, 1 << 20).map(|_| ()),
                Err(e) => Err(e),
            };
            for cut in 0..file.len() {
                let _ = read(&file[..cut]);
            }
            for _ in 0..4000 {
                let mut bad = file.clone();
                for _ in 0..2 {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let at = (x >> 8) as usize % bad.len().min(700);
                    bad[at] = (x >> 3) as u8;
                }
                let _ = read(&bad);
            }
        }
    }
}
