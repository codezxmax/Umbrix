//! WebSocket connections (RFC 6455) on top of the server in `server.rs`: the handshake, the
//! frames and the queue of what is still to be sent.

use crate::native_crypto::{base64_encode, sha1};
use crate::server::{Request, Response, Room};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Longest message accepted from a client.
const MAX_MESSAGE: usize = 1024 * 1024;
/// What a client that does not read may leave waiting before it is disconnected.
const MAX_PENDING: usize = 8 * 1024 * 1024;
/// With more than this waiting, there is no hurry to say that the server is still here.
const ENOUGH_PENDING: usize = 64 * 1024;
/// What a waiting frame takes in memory besides its bytes.
const FRAME_COST: usize = 64;
/// A silent connection is asked whether it is still there, and closed at the second time.
const PING_EVERY: Duration = Duration::from_secs(30);
/// How long to wait for the other side once this one has said goodbye.
const CLOSING: Duration = Duration::from_secs(5);

const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

const NORMAL: u16 = 1000;
const BAD_PROTOCOL: u16 = 1002;
const BAD_TEXT: u16 = 1007;
const TOO_BIG: u16 = 1009;
const TRY_LATER: u16 = 1013;

#[derive(Debug, PartialEq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
}

fn has_token(req: &Request, header: &str, token: &str) -> bool {
    req.headers
        .iter()
        .filter(|(k, _)| k == header)
        .flat_map(|(_, v)| v.split(','))
        .any(|v| v.trim().eq_ignore_ascii_case(token))
}

/// Whether the client asks to turn the connection into a WebSocket.
pub fn is_upgrade(req: &Request) -> bool {
    req.method == "GET" && has_token(req, "connection", "upgrade") && has_token(req, "upgrade", "websocket")
}

/// The answer that accepts a handshake, or the one that refuses it.
pub fn accept(req: &Request) -> Result<Vec<u8>, Response> {
    if req.header("sec-websocket-version") != Some("13") {
        let mut res = Response::text(426, "426 Se requiere la versión 13 de WebSocket");
        res.headers.push(("Sec-WebSocket-Version".into(), "13".into()));
        return Err(res);
    }
    // 16 bytes in Base64. What they say does not matter.
    let key = req.header("sec-websocket-key").unwrap_or_default();
    let valid = |b: u8| b.is_ascii_alphanumeric() || b == b'+' || b == b'/';
    if key.len() != 24 || !key.ends_with("==") || !key.bytes().take(22).all(valid) {
        return Err(Response::text(400, "400 Falta una clave válida de WebSocket"));
    }
    let proof = sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    Ok(format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {}\r\n\r\n",
        base64_encode(&proof)
    )
    .into_bytes())
}

/// A frame from the server, which is never masked nor split.
fn frame(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 10);
    out.push(0x80 | kind);
    match data.len() {
        n @ 0..=125 => out.push(n as u8),
        n @ 126..=0xffff => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(data);
    out
}

#[derive(Debug, PartialEq)]
enum Event {
    Message(Message),
    Ping(Vec<u8>),
    Pong,
    /// With the code to answer, if the client gave one.
    Close(Option<u16>),
}

/// Joins the bytes of a client into messages. An error is the code to close with.
#[derive(Default)]
struct Decoder {
    buffer: Vec<u8>,
    /// Kind and data of a message whose last part has not arrived.
    partial: Option<(u8, Vec<u8>)>,
}

impl Decoder {
    /// Bytes waiting for the rest of their message.
    fn size(&self) -> usize {
        self.buffer.len() + self.partial.as_ref().map_or(0, |(_, data)| data.len())
    }

    fn next(&mut self) -> Result<Option<Event>, u16> {
        while let Some((last, kind, data)) = self.next_frame()? {
            let done = match (kind, self.partial.take()) {
                (CLOSE, _) => return close_event(&data).map(Some),
                // These may come between the parts of a message.
                (PING | PONG, partial) => {
                    self.partial = partial;
                    return Ok(Some(if kind == PING { Event::Ping(data) } else { Event::Pong }));
                }
                (0, Some((kind, mut all))) => {
                    if all.len() + data.len() > MAX_MESSAGE {
                        return Err(TOO_BIG);
                    }
                    all.extend_from_slice(&data);
                    (kind, all)
                }
                (TEXT | BINARY, None) => (kind, data),
                _ => return Err(BAD_PROTOCOL),
            };
            if !last {
                self.partial = Some(done);
                continue;
            }
            return Ok(Some(Event::Message(match done {
                (TEXT, data) => Message::Text(String::from_utf8(data).map_err(|_| BAD_TEXT)?),
                (_, data) => Message::Binary(data),
            })));
        }
        Ok(None)
    }

    /// Whether it is the last part, its kind and its data. Nothing if it is incomplete.
    fn next_frame(&mut self) -> Result<Option<(bool, u8, Vec<u8>)>, u16> {
        let b = &self.buffer;
        let [first, second, ..] = b[..] else {
            return Ok(None);
        };
        let (last, kind) = (first & 0x80 != 0, first & 0x0f);
        let control = kind >= CLOSE;
        // Clients must mask what they send, and nobody agreed on any extension.
        if first & 0x70 != 0 || second & 0x80 == 0 || !matches!(kind, 0..=BINARY | CLOSE..=PONG) {
            return Err(BAD_PROTOCOL);
        }
        let (len, mut at) = match second & 0x7f {
            126 => match b.get(2..4) {
                Some(n) => (u64::from(u16::from_be_bytes([n[0], n[1]])), 4),
                None => return Ok(None),
            },
            127 => match b.get(2..10) {
                Some(n) => (u64::from_be_bytes(n.try_into().expect("eight bytes")), 10),
                None => return Ok(None),
            },
            n => (u64::from(n), 2),
        };
        if control && (len > 125 || !last) {
            return Err(BAD_PROTOCOL);
        }
        // Refused before it arrives, so it never takes memory.
        if len > MAX_MESSAGE as u64 {
            return Err(TOO_BIG);
        }
        let len = len as usize;
        let Some(mask) = b.get(at..at + 4).map(|m| [m[0], m[1], m[2], m[3]]) else {
            return Ok(None);
        };
        at += 4;
        let Some(data) = b.get(at..at + len) else {
            return Ok(None);
        };
        let data = data.iter().zip(mask.iter().cycle()).map(|(x, m)| x ^ m).collect();
        self.buffer.drain(..at + len);
        Ok(Some((last, kind, data)))
    }
}

fn close_event(data: &[u8]) -> Result<Event, u16> {
    let [high, low, reason @ ..] = data else {
        return if data.is_empty() { Ok(Event::Close(None)) } else { Err(BAD_PROTOCOL) };
    };
    let code = u16::from_be_bytes([*high, *low]);
    if !matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999) {
        return Err(BAD_PROTOCOL);
    }
    std::str::from_utf8(reason).map_err(|_| BAD_TEXT)?;
    Ok(Event::Close(Some(code)))
}

/// The side of a connection that anyone may write to, from any thread.
pub struct Socket {
    pub id: i64,
    out: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    pending: AtomicUsize,
    /// When this side said goodbye. The other one has a moment to answer.
    closing: OnceLock<Instant>,
    stream: TcpStream,
}

type Registry = Mutex<HashMap<i64, Arc<Socket>>>;

/// Every open connection of this process, so `web.send` finds them by number.
fn registry() -> MutexGuard<'static, HashMap<i64, Arc<Socket>>> {
    static OPEN: OnceLock<Registry> = OnceLock::new();
    OPEN.get_or_init(Registry::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

pub fn find(id: i64) -> Option<Arc<Socket>> {
    registry().get(&id).cloned()
}

pub fn count() -> usize {
    registry().len()
}

impl Socket {
    /// Registers a connection. What is sent to it waits until `serve` starts.
    pub fn open(stream: TcpStream) -> (Arc<Self>, mpsc::Receiver<Vec<u8>>) {
        static NEXT: AtomicI64 = AtomicI64::new(1);
        let (out, queue) = mpsc::channel();
        let socket = Arc::new(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            out: Mutex::new(Some(out)),
            pending: AtomicUsize::new(0),
            closing: OnceLock::new(),
            stream,
        });
        registry().insert(socket.id, Arc::clone(&socket));
        (socket, queue)
    }

    pub fn forget(&self) {
        registry().remove(&self.id);
        self.queue().take();
    }

    fn is_closing(&self) -> bool {
        self.closing.get().is_some()
    }

    fn queue(&self) -> MutexGuard<'_, Option<mpsc::Sender<Vec<u8>>>> {
        self.out.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, bytes: Vec<u8>) -> bool {
        let size = bytes.len() + FRAME_COST;
        if self.pending.fetch_add(size, Ordering::Relaxed) + size > MAX_PENDING {
            // It stopped reading long ago: the others must not pay for it.
            let _ = self.stream.shutdown(Shutdown::Both);
            return false;
        }
        self.queue().as_ref().is_some_and(|q| q.send(bytes).is_ok())
    }

    /// Never waits. False if the connection is already closed.
    pub fn send(&self, message: &Message) -> bool {
        self.push(match message {
            Message::Text(s) => frame(TEXT, s.as_bytes()),
            Message::Binary(b) => frame(BINARY, b),
        })
    }

    fn pong(&self, data: &[u8]) {
        if self.pending.load(Ordering::Relaxed) < ENOUGH_PENDING {
            self.push(frame(PONG, data));
        }
    }

    /// Says goodbye after everything already sent.
    pub fn close(&self, code: u16, reason: &str) {
        self.goodbye(Some(code), reason);
    }

    fn goodbye(&self, code: Option<u16>, reason: &str) {
        let mut data = code.map(|c| c.to_be_bytes().to_vec()).unwrap_or_default();
        // The whole frame cannot carry more than 125 bytes.
        let mut end = reason.len().min(123);
        while !reason.is_char_boundary(end) {
            end -= 1;
        }
        data.extend_from_slice(&reason.as_bytes()[..end]);
        let _ = self.closing.set(Instant::now());
        self.push(frame(CLOSE, &data));
        self.queue().take();
        let _ = self.stream.set_read_timeout(Some(CLOSING));
    }
}

/// Runs an accepted connection until it ends. `early` is what the client sent right after
/// the handshake, and `on_message` returns false when nobody listens any more.
pub fn serve(
    socket: &Arc<Socket>,
    answer: Vec<u8>,
    queue: mpsc::Receiver<Vec<u8>>,
    early: Vec<u8>,
    on_message: impl FnMut(Message) -> bool,
) -> io::Result<()> {
    let mut writer = socket.stream.try_clone()?;
    writer.write_all(&answer)?;
    let sent = Arc::clone(socket);
    let writing = thread::Builder::new().spawn(move || {
        for bytes in queue {
            if writer.write_all(&bytes).is_err() {
                let _ = writer.shutdown(Shutdown::Both);
                break;
            }
            sent.pending.fetch_sub(bytes.len() + FRAME_COST, Ordering::Relaxed);
        }
        // Tells the client that nothing else will come.
        let _ = writer.shutdown(Shutdown::Write);
    })?;
    let result = read_messages(socket, early, on_message);
    socket.forget();
    let _ = writing.join();
    result
}

/// Hangs up on a client that did something wrong, or came at a bad time.
fn part_with(socket: &Socket, code: u16) -> io::Result<()> {
    socket.close(code, "");
    // Reads what was on its way: closing with data unread would make the system drop the
    // goodbye.
    let mut stream = &socket.stream;
    let mut chunk = [0u8; 16 * 1024];
    let until = Instant::now() + CLOSING;
    while Instant::now() < until && matches!(stream.read(&mut chunk), Ok(n) if n > 0) {}
    Ok(())
}

fn read_messages(
    socket: &Socket,
    early: Vec<u8>,
    mut on_message: impl FnMut(Message) -> bool,
) -> io::Result<()> {
    let mut decoder = Decoder {
        buffer: early,
        partial: None,
    };
    let mut room = Room::new(MAX_MESSAGE);
    let mut stream = &socket.stream;
    if !socket.is_closing() {
        stream.set_read_timeout(Some(PING_EVERY))?;
    }
    let mut asked = false;
    let mut chunk = [0u8; 16 * 1024];
    loop {
        loop {
            let event = match decoder.next() {
                Ok(Some(event)) => event,
                Ok(None) if room.set(decoder.size()) => break,
                Ok(None) => return part_with(socket, TRY_LATER),
                Err(code) => return part_with(socket, code),
            };
            match event {
                // After its own goodbye the server does not listen.
                Event::Message(_) if socket.is_closing() => {}
                Event::Message(m) => {
                    if !on_message(m) {
                        return Ok(());
                    }
                }
                Event::Ping(data) => socket.pong(&data),
                Event::Pong => {}
                Event::Close(code) => {
                    if !socket.is_closing() {
                        socket.goodbye(code.map(|_| NORMAL), "");
                    }
                    return Ok(());
                }
            }
        }
        if socket.closing.get().is_some_and(|at| at.elapsed() > CLOSING) {
            return Ok(());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                decoder.buffer.extend_from_slice(&chunk[..n]);
                asked = false;
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                if asked || socket.is_closing() {
                    return Ok(());
                }
                asked = true;
                socket.push(frame(PING, b""));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame as a client sends it.
    fn masked(first: u8, data: &[u8]) -> Vec<u8> {
        let mut out = frame(first & 0x0f, data);
        out[0] = first;
        out[1] |= 0x80;
        let header = out.len() - data.len();
        let mask = [7, 0, 255, 42];
        for (b, m) in out[header..].iter_mut().zip(mask.iter().cycle()) {
            *b ^= m;
        }
        out.splice(header..header, mask);
        out
    }

    /// Everything that comes out of some bytes, given one by one.
    fn decode(bytes: &[u8]) -> Result<Vec<Event>, u16> {
        let mut d = Decoder::default();
        let mut out = Vec::new();
        for b in bytes {
            d.buffer.push(*b);
            while let Some(e) = d.next()? {
                out.push(e);
            }
        }
        Ok(out)
    }

    #[test]
    fn the_handshake_follows_the_example_of_the_standard() {
        let ask = |headers: &[(&str, &str)]| Request {
            method: "GET".into(),
            target: "/".into(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body: Vec::new(),
            ip: String::new(),
        };
        let mut headers = vec![
            ("connection", "keep-alive, Upgrade"),
            ("upgrade", "WebSocket"),
            ("sec-websocket-version", "13"),
            ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ];
        let req = ask(&headers);
        assert!(is_upgrade(&req));
        let answer = String::from_utf8(accept(&req).unwrap()).unwrap();
        assert!(answer.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
        headers[3].1 = "corta";
        assert_eq!(accept(&ask(&headers)).unwrap_err().status, 400);
        headers[2].1 = "8";
        assert_eq!(accept(&ask(&headers)).unwrap_err().status, 426);
        assert!(!is_upgrade(&ask(&headers[1..])));
    }

    #[test]
    fn joins_the_parts_of_a_message() {
        let long = "ñ".repeat(40_000);
        let bytes = [
            masked(0x81, "¡hola!".as_bytes()),
            masked(0x01, &long.as_bytes()[..3]),
            masked(0x89, b"eco"),
            masked(0x00, &long.as_bytes()[3..300]),
            masked(0x8a, b""),
            masked(0x80, &long.as_bytes()[300..]),
            masked(0x82, &[0, 255]),
            masked(0x88, &[3, 232, b'x']),
        ];
        assert_eq!(
            decode(&bytes.concat()).unwrap(),
            [
                Event::Message(Message::Text("¡hola!".into())),
                Event::Ping(b"eco".to_vec()),
                Event::Pong,
                Event::Message(Message::Text(long)),
                Event::Message(Message::Binary(vec![0, 255])),
                Event::Close(Some(1000)),
            ]
        );
    }

    #[test]
    fn a_client_that_only_asks_does_not_fill_the_memory() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let _client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        // Nothing leaves, because nobody started to send.
        let (socket, queue) = Socket::open(listener.accept().unwrap().0);
        for _ in 0..100_000 {
            socket.pong(b"");
        }
        let waiting = socket.pending.load(Ordering::Relaxed);
        socket.forget();
        assert!(waiting <= ENOUGH_PENDING + FRAME_COST + 2, "{waiting}");
        assert_eq!(queue.iter().count(), waiting / (FRAME_COST + 2));
    }

    #[test]
    fn refuses_what_the_standard_forbids() {
        let no_mask = frame(TEXT, b"x");
        let huge = [0x81, 0xff, 0, 0, 0, 1, 0, 0, 0, 0];
        let cases: [(Vec<u8>, u16); 10] = [
            (no_mask, BAD_PROTOCOL),
            (huge.to_vec(), TOO_BIG),
            (masked(0xc1, b"x"), BAD_PROTOCOL),
            (masked(0x83, b"x"), BAD_PROTOCOL),
            (masked(0x80, b"x"), BAD_PROTOCOL),
            (masked(0x09, b"x"), BAD_PROTOCOL),
            (masked(0x89, &[0; 126]), BAD_PROTOCOL),
            ([masked(0x01, b"x"), masked(0x81, b"y")].concat(), BAD_PROTOCOL),
            (masked(0x81, &[0xc3, 0x28]), BAD_TEXT),
            (masked(0x88, &[0, 1]), BAD_PROTOCOL),
        ];
        for (bytes, code) in cases {
            assert_eq!(decode(&bytes), Err(code), "{bytes:?}");
        }
        let half = masked(0x01, &vec![0; MAX_MESSAGE / 2 + 1]);
        let mut d = Decoder {
            buffer: [half, masked(0x80, &vec![0; MAX_MESSAGE / 2 + 1])].concat(),
            partial: None,
        };
        assert_eq!(d.next(), Err(TOO_BIG));
    }
}
