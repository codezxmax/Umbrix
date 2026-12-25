//! Messages on the standard streams, each one after a `Content-Length` header.

use std::io::{self, BufRead, Write};

/// Longer messages are not from an editor.
const MAX_MESSAGE: usize = 256 * 1024 * 1024;

/// The next message, or nothing when the other side has closed.
pub fn read(input: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut length = None;
    loop {
        let mut line = Vec::new();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        let line = String::from_utf8_lossy(&line);
        let line = line.trim();
        if line.is_empty() {
            match length {
                Some(_) => break,
                // Loose line breaks between messages do no harm.
                None => continue,
            }
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let length = length.unwrap_or(0);
    if length > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "mensaje demasiado grande",
        ));
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

pub fn write(output: &mut impl Write, body: &str) -> io::Result<()> {
    write!(output, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_round_trip() {
        let mut wire = Vec::new();
        write(&mut wire, "{\"a\":\"ñ🚀\"}").unwrap();
        wire.extend(b"\r\ncontent-type: x\r\nCONTENT-LENGTH: 2\r\n\r\n{}");
        let mut input = &wire[..];
        assert_eq!(read(&mut input).unwrap().as_deref(), Some("{\"a\":\"ñ🚀\"}"));
        assert_eq!(read(&mut input).unwrap().as_deref(), Some("{}"));
        assert_eq!(read(&mut input).unwrap(), None);
    }
}
