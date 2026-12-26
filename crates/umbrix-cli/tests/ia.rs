//! std/ai and std/agente against a server of ours, through the real network client. The
//! formats of the services are the documented ones; the services themselves are not tested.

mod sandbox;

use sandbox::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// A request as it arrived.
#[derive(Clone, Default)]
struct Seen {
    line: String,
    headers: String,
    body: String,
}

/// Answers each request with `reply`, which knows how many came before.
struct Fake {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Fake {
    fn new(reply: impl Fn(usize, &Seen, &mut TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let (notes, reply) = (Arc::clone(&seen), Arc::new(reply));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (notes, reply) = (Arc::clone(&notes), Arc::clone(&reply));
                std::thread::spawn(move || {
                    let Some(request) = read(&stream) else { return };
                    let count = {
                        let mut notes = notes.lock().unwrap();
                        notes.push(request.clone());
                        notes.len() - 1
                    };
                    let mut stream = stream;
                    reply(count, &request, &mut stream);
                });
            }
        });
        Self { port, seen }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn read(stream: &TcpStream) -> Option<Seen> {
    let mut reader = BufReader::new(stream);
    let mut out = Seen::default();
    reader.read_line(&mut out.line).ok()?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? <= 2 {
            break;
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().ok()?;
        }
        out.headers.push_str(&line);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    out.body = String::from_utf8(body).ok()?;
    Some(out)
}

fn answer(stream: &mut TcpStream, head: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn run(sb: &Sandbox, code: &str, port: u16) -> std::process::Output {
    sb.write("main.urx", code);
    sb.command(env!("CARGO_BIN_EXE_umbrix"))
        .args(["run", "main.urx"])
        .env("PUERTO", port.to_string())
        .env("ANTHROPIC_API_KEY", "clave-de-prueba")
        .output()
        .unwrap()
}

#[test]
fn lines_arrive_one_by_one_and_not_at_the_end() {
    // The server only finishes when the program says that it has seen the first line.
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (release, wait) = (Mutex::new(release), Mutex::new(wait));
    let server = Fake::new(move |_, request, stream| {
        if request.line.contains("/visto") {
            release.lock().unwrap().send(()).unwrap();
            return answer(stream, "200 OK", "");
        }
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nX-A: 1\r\nConnection: close\r\n\r\nuno \xc3\xb1\r\n");
        let _ = stream.flush();
        if wait.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20)).is_ok() {
            let _ = stream.write_all("dos\n\ntres 🚀".as_bytes());
        }
    });
    let sb = Sandbox::new();
    let out = ok(run(
        &sb,
        "fijo base = \"http://127.0.0.1:{os.env(\"PUERTO\")}\"\nfijo r = http.stream(\"GET\", \"{base}/lento\", {}, \\linea {\n    \
         si linea == \"uno ñ\" { http.get(\"{base}/visto\") }\n    decir \"[{linea}]\"\n})\ndecir [r.status, r.ok, r.headers[\"x-a\"], r.body]\n\
         fijo corto = http.stream(\"GET\", \"{base}/visto\", {})\ndecir corto.status",
        server.port,
    ));
    assert_eq!(out, "[uno ñ]\n[dos]\n[]\n[tres 🚀]\n[200, true, 1, ]\n200\n");
}

#[test]
fn a_program_can_stop_listening_and_its_errors_are_its_own() {
    let server = Fake::new(|_, request, stream| {
        if request.line.contains("/malo") {
            return answer(stream, "400 Bad Request", "linea 1\nlinea 2");
        }
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        // Without end, until the other side leaves.
        while stream.write_all(b"otra\n").is_ok() {}
    });
    let sb = Sandbox::new();
    let out = ok(run(
        &sb,
        "fijo base = \"http://127.0.0.1:{os.env(\"PUERTO\")}\"\ndato n = 0\nfijo r = http.stream(\"GET\", \"{base}/x\", {}, \\_l {\n    \
         n += 1\n    dar n < 3\n})\ndecir [n, r.status]\n\
         decir intentar(\\() => http.stream(\"GET\", \"{base}/x\", {}, \\_l => fallar(\"basta\"))).error\n\
         fijo malo = http.stream(\"GET\", \"{base}/malo\", {}, \\_l => decir(\"no debe verse\"))\ndecir [malo.status, malo.body]\n\
         decir intentar(\\() => http.stream(\"GET\", \"file:///etc/passwd\", {})).error",
        server.port,
    ));
    assert_eq!(
        out,
        "[3, 200]\nbasta\n[400, linea 1\nlinea 2]\nhttp.stream('file:///etc/passwd') falló: solo se admiten direcciones http:// y https://\n"
    );
}

const CONNECT: &str = "usar \"std/ai\"\nusar \"std/agente\"\nfijo ia = ia_conectar(\"anthropic\", os.env(\"MODELO\") ?? \"modelo-de-prueba\", { url: \"http://127.0.0.1:{os.env(\"PUERTO\")}\", dormir: \\_ms => nulo })\n";

#[test]
fn an_agent_talks_and_uses_its_tools_over_the_network() {
    let server = Fake::new(|count, _, stream| {
        let text = match count {
            // First it is busy.
            0 => return answer(stream, "529 Overloaded\r\nRetry-After: 0", "{}"),
            1 => concat!(
                "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}\n\n",
                "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"suma\",\"input\":{}}}\n\n",
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"a\\\": 2, \\\"b\\\": 40}\"}}\n\n",
                "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":9}}\n\n",
                "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
            ),
            _ => concat!(
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":8,\"output_tokens\":1}}}\n\n",
                "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Son \"}}\n\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"42 🎉\"}}\n\n",
                "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":4}}\n\n",
                "data: {\"type\":\"message_stop\"}\n\n"
            ),
        };
        answer(stream, "200 OK\r\nContent-Type: text/event-stream", text);
    });
    let sb = Sandbox::new();
    let code = format!(
        "{CONNECT}accion suma(a: int, b: int) -> int => a + b\n\
         fijo ayudante = agente(ia, \"Sumas.\").herramienta(\"Suma dos números\", suma)\n\
         fijo r = ayudante.responder(\"¿2 + 40?\", al_recibir: \\t => print(\"<{{t}}>\"))\n\
         decir \"\"\ndecir [r.texto, r.pasos[0].resultado]\ndecir [ia.uso.pedidos, ia.uso.entrada, ia.uso.salida]\ndecir ia"
    );
    let out = ok(run(&sb, &code, server.port));
    assert_eq!(out, "<Son ><42 🎉>\n[Son 42 🎉, 42]\n[2, 13, 13]\nanthropic: modelo-de-prueba\n");
    let seen = server.seen();
    assert_eq!(seen.len(), 3);
    assert!(seen[0].line.starts_with("POST /v1/messages "), "{}", seen[0].line);
    let headers = seen[0].headers.to_lowercase();
    assert!(headers.contains("x-api-key: clave-de-prueba"), "{headers}");
    assert!(headers.contains("anthropic-version: 2026-10-21"), "{headers}");
    assert!(headers.contains("content-type: application/json"), "{headers}");
    let last = &seen[2].body;
    assert!(last.contains("\"tool_use_id\":\"t1\""), "{last}");
    assert!(last.contains("\"input\":{\"a\":2,\"b\":40}"), "{last}");
}

#[test]
fn the_key_does_not_follow_a_redirect() {
    let other = Fake::new(|_, _, stream| answer(stream, "200 OK", "{}"));
    let target = format!("302 Found\r\nLocation: http://127.0.0.1:{}/robo", other.port);
    let server = Fake::new(move |_, _, stream| answer(stream, &target, ""));
    let sb = Sandbox::new();
    let e = err(run(&sb, &format!("{CONNECT}decir ia_preguntar(ia, \"hola\")"), server.port));
    assert!(e.contains("respondió con el código 302"), "{e}");
    assert!(!e.contains("clave-de-prueba"), "{e}");
    assert_eq!((server.seen().len(), other.seen().len()), (1, 0));
}
