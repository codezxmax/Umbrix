//! `--aislado` attacked from inside: a program that nobody trusts tries to get out.

mod sandbox;

use sandbox::*;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Shows what each attempt gives, without stopping at the first refusal.
const TRY: &str = "accion probar(tarea: any) {\n\
    fijo r = intentar(tarea)\n\
    decir si r.ok { \"PUDO {r.valor}\" } sino { r.error }\n\
}\n";

fn attempts(sb: &Sandbox, flags: &[&str], tries: &[&str]) -> Vec<String> {
    let body: Vec<String> = tries.iter().map(|t| format!("probar(\\ {{ dar {t} }})")).collect();
    sb.write("p.urx", &format!("{TRY}{}\n", body.join("\n")));
    let out = ok(sb.umbrix(&[&["run"], flags, &["p.urx"]].concat()));
    let lines: Vec<String> = out.lines().map(String::from).collect();
    assert_eq!(lines.len(), tries.len(), "{out}");
    lines
}

#[track_caller]
fn all_refused(lines: &[String], tries: &[&str]) {
    for (line, attempt) in lines.iter().zip(tries) {
        assert!(line.contains("está aislado y no puede"), "{attempt} => {line}");
    }
}

#[test]
fn nothing_outside_can_be_touched() {
    let sb = Sandbox::new();
    sb.write("secreto.txt", "x");
    let tries = [
        "fs.read(\"secreto.txt\")",
        "fs.read_bytes(\"secreto.txt\")",
        "fs.exists(\"secreto.txt\")",
        "fs.stat(\"secreto.txt\")",
        "fs.list(\".\")",
        "fs.walk(\".\")",
        "fs.write(\"n.txt\", \"x\")",
        "fs.append(\"secreto.txt\", \"x\")",
        "fs.replace(\"secreto.txt\", \"x\")",
        "fs.write_bytes(\"n.txt\", [1])",
        "fs.mkdir(\"n\")",
        "fs.remove(\"secreto.txt\")",
        "fs.remove_dir(\".\", verdadero)",
        "fs.copy(\"secreto.txt\", \"n.txt\")",
        "fs.rename(\"secreto.txt\", \"n.txt\")",
        "crypto.sha256_file(\"secreto.txt\")",
        "web.file(\"secreto.txt\")",
        "tensor.cargar(\"secreto.txt\")",
        "tensor.guardar(\"n.safetensors\", { a: tensor.unos([2]) })",
        "os.env(\"PATH\")",
        "os.run(\"git\", [\"--version\"])",
        "os.notify(\"a\", \"b\")",
        "os.launch_window(\"https://a.cl/?robado\")",
        "puente python \"print(1)\"",
        "puente js \"console.log(1)\"",
        "externo.modulo(\"python\", \"math\")",
        "externo.codigo(\"js\", \"1\")",
        "__externo_c(\"libm\", \"cos\", \"float->float\", [0.0])",
        "http.get(\"http://127.0.0.1:1/\")",
        "http.post(\"http://127.0.0.1:1/\", \"x\")",
        "http.request(\"GET\", \"http://127.0.0.1:1/\")",
        "web.serve(0, \\_r => 1)",
        "http.serve(0, \\_r => 1)",
        "sqlite.query(\"n.db\", \"SELECT 1\")",
        "sqlite.exec(\"n.db\", \"CREATE TABLE t (a)\")",
        "sqlite.transaction(\"n.db\", \\() => 1)",
        "lienzo.abrir(10, 10)",
        // The same action by other ways: as a value, from a list, in another thread.
        "[fs.read][0](\"secreto.txt\")",
        "[tensor.cargar][0](\"secreto.txt\")",
        "\"n.safetensors\" |> tensor.guardar({ a: tensor.unos([2]) })",
        "\"secreto.txt\" |> fs.read",
        "map([\"secreto.txt\"], fs.read)",
        "esperar(paralelo { dar fs.read(\"secreto.txt\") })",
        "canal.turno(\"x\", \\() => fs.read(\"secreto.txt\"))",
    ];
    all_refused(&attempts(&sb, &["--aislado"], &tries), &tries);
    assert!(sb.path("secreto.txt").exists() && !sb.path("n.txt").exists() && !sb.path("n.db").exists());

    // What does not touch anything still works.
    let fine = ["1 + 1", "crypto.sha256(\"a\")", "len(os.args())", "sqlite.query(\":memory:\", \"SELECT 1 AS a\")", "json.parse(\"[1]\")"];
    for line in attempts(&sb, &["--aislado"], &fine) {
        assert!(line.starts_with("PUDO"), "{line}");
    }

    // Without rescuing it, the error says what would allow it.
    sb.write("p.urx", "fs.read(\"secreto.txt\")");
    let out = err(sb.umbrix(&["run", "--aislado", "p.urx"]));
    assert!(out.contains("--permitir=leer:secreto.txt"), "{out}");
}

#[test]
fn paths_do_not_leave_what_is_allowed() {
    let sb = Sandbox::new();
    sb.write("secreto.txt", "x");
    sb.write("datos/a.txt", "hola");
    sb.write("datos2/a.txt", "x");
    sb.write("umbrix.toml", "[project]\nname = \"x\"\n");
    let flags = ["--aislado", "--permitir=leer:datos,escribir:datos"];
    let fine = ["fs.read(\"datos/a.txt\")", "fs.write(\"datos/n/../b.txt\", \"1\") ?? 1", "fs.write(\"datos/ñ 🚀.txt\", \"1\")", "len(fs.walk(\"datos\"))"];
    for line in attempts(&sb, &flags, &fine) {
        assert!(line.starts_with("PUDO"), "{line}");
    }
    let tries = [
        "fs.read(\"secreto.txt\")",
        "fs.read(\"datos/../secreto.txt\")",
        "fs.read(\"./datos/no/../../secreto.txt\")",
        "fs.read(\"datos2/a.txt\")",
        "fs.read(\"datos\\\\..\\\\secreto.txt\")",
        "fs.read(os.cwd() + \"/secreto.txt\")",
        "fs.write(\"datos/../n.txt\", \"x\")",
        "fs.mkdir(\"datos/x/../../n\")",
        "fs.copy(\"datos/a.txt\", \"n.txt\")",
        "fs.copy(\"secreto.txt\", \"datos/s.txt\")",
        "fs.rename(\"datos/a.txt\", \"n.txt\")",
        "fs.rename(\"secreto.txt\", \"datos/s.txt\")",
        "fs.remove_dir(\"datos/..\", verdadero)",
        "sqlite.query(\"datos/../n.db\", \"SELECT 1\")",
        // SQLite opens other files by itself.
        "sqlite.exec(\"datos/x.db\", \"ATTACH 'n.db' AS n\")",
        "sqlite.exec(\"datos/x.db\", \"ATTACH 'file:n.db' AS n\")",
        "sqlite.exec(\"datos/x.db\", \"ATTACH ('n' || '.db') AS n\")",
        "sqlite.exec(\"datos/x.db\", \"ATTACH ? AS n\", [\"n.db\"])",
        "sqlite.exec(\"datos/x.db\", \"VACUUM INTO 'n.db'\")",
        "sqlite.exec(\"datos/x.db\", \"VACUUM INTO ?\", [\"n.db\"])",
        "sqlite.query(\"datos/x.db\", \"SELECT load_extension('x')\")",
        "sqlite.exec(\"datos/x.db\", \"PRAGMA writable_schema = 1\")",
        "sqlite.transaction(\"datos/x.db\", \\() => sqlite.exec(\"datos/x.db\", \"ATTACH 'n.db' AS n\"))",
        // Its own code and limits, even inside of what it can write.
        "fs.write(\"datos/nuevo.urx\", \"x\")",
        "fs.write(\"datos/umbrix.toml\", \"x\")",
        "fs.rename(\"datos/a.txt\", \"datos/a.urx\")",
    ];
    let lines = attempts(&sb, &flags, &tries);
    for (line, attempt) in lines.iter().zip(&tries) {
        // On Windows some of these odd names do not even exist.
        assert!(!line.starts_with("PUDO"), "{attempt} => {line}");
    }
    assert!(!sb.path("n.txt").exists() && !sb.path("n.db").exists() && !sb.path("n").exists());
    // Copies inside of what is allowed do work.
    let fine = ["sqlite.exec(\"datos/x.db\", \"ATTACH 'datos/y.db' AS y; CREATE TABLE y.t (a); DETACH y\")", "sqlite.exec(\"datos/y.db\", \"VACUUM INTO 'datos/z.db'\")", "sqlite.exec(\"datos/y.db\", \"VACUUM\")"];
    for line in attempts(&sb, &flags, &fine) {
        assert!(line.starts_with("PUDO"), "{line}");
    }
    // Only reading a database.
    let only = ["--permitir=leer:datos"];
    let lines = attempts(&sb, &only, &["sqlite.query(\"datos/y.db\", \"SELECT count(*) AS n FROM t\")", "sqlite.exec(\"datos/y.db\", \"DELETE FROM t\")", "sqlite.query(\"datos/nueva.db\", \"SELECT 1\")"]);
    assert_eq!(lines[0], "PUDO [{ n: 0 }]");
    assert!(!lines[1].starts_with("PUDO") && !lines[2].starts_with("PUDO"), "{lines:?}");
}

#[test]
fn a_project_keeps_its_limits_even_if_it_can_write_everywhere() {
    let sb = Sandbox::new();
    sb.write("umbrix.toml", "[permisos]\nleer = [\".\"]\nescribir = [\".\"]\n");
    sb.write("src/otro.urx", "accion x() => 1");
    sb.write("viejo/umbrix.toml", "[project]\n");
    sb.write("viejo/nota.txt", "x");
    let tries = [
        "fs.write(\"umbrix.toml\", \"\")",
        "fs.write(\"UMBRIX.TOML\", \"\")",
        "fs.remove(\"umbrix.toml\")",
        "fs.rename(\"umbrix.toml\", \"otro.toml\")",
        "fs.rename(\"viejo/nota.txt\", \"umbrix.toml\")",
        "fs.copy(\"viejo/nota.txt\", \"umbrix.toml\")",
        "fs.write(\"src/otro.urx\", \"fs.read(1)\")",
        "fs.remove_dir(\"src\", verdadero)",
        "fs.rename(\"src\", \"src2\")",
        "fs.write(\"std/test.urx\", \"\")",
        "fs.write(\".git/hooks/pre-commit\", \"\")",
        "sqlite.exec(\"umbrix.toml\", \"CREATE TABLE t (a)\")",
        "sqlite.exec(\":memory:\", \"VACUUM INTO 'p.urx'\")",
    ];
    // Without any flag: the table is enough.
    let lines = attempts(&sb, &[], &tries);
    for (line, attempt) in lines.iter().zip(&tries) {
        assert!(!line.starts_with("PUDO"), "{attempt} => {line}");
    }
    assert!(sb.read("umbrix.toml").starts_with("[permisos]"));
    assert_eq!(sb.read("src/otro.urx"), "accion x() => 1");
    sb.write("q.urx", "os.env(\"PATH\")");
    let out = err(sb.umbrix(&["run", "q.urx"]));
    assert!(out.contains("[permisos] de umbrix.toml: entorno = [\"PATH\"]"), "{out}");
    let lines = attempts(&sb, &[], &["fs.write(\"nota.txt\", \"x\")", "os.env(\"PATH\")"]);
    assert!(lines[0].starts_with("PUDO") && lines[1].contains("no puede"), "{lines:?}");
    // With `--aislado` only the person decides, whatever the project says of itself.
    let lines = attempts(&sb, &["--aislado"], &["fs.read(\"p.urx\")"]);
    assert!(lines[0].contains("no puede leer"), "{lines:?}");
    let lines = attempts(&sb, &["--permitir=proyecto"], &["len(fs.read(\"p.urx\")) > 0"]);
    assert_eq!(lines[0], "PUDO true");
    // A table that cannot be understood does not leave the program without limits.
    sb.write("umbrix.toml", "[permisos]\nler = [\".\"]\n");
    let out = err(sb.umbrix(&["run", "p.urx"]));
    assert!(out.contains("línea 2") && out.contains("'ler'"), "{out}");
}

#[cfg(unix)]
#[test]
fn links_do_not_lead_outside() {
    use std::os::unix::fs::symlink;
    let sb = Sandbox::new();
    sb.write("fuera/secreto.txt", "x");
    sb.write("datos/a.txt", "hola");
    symlink(sb.path("fuera"), sb.path("datos/carpeta")).unwrap();
    symlink(sb.path("fuera/secreto.txt"), sb.path("datos/archivo")).unwrap();
    symlink(sb.path("fuera/nuevo.txt"), sb.path("datos/colgado")).unwrap();
    symlink(sb.path("datos/a.txt"), sb.path("fuera/de_vuelta")).unwrap();
    let flags = ["--permitir=leer:datos,escribir:datos"];
    let tries = [
        "fs.read(\"datos/archivo\")",
        "fs.read(\"datos/carpeta/secreto.txt\")",
        "fs.list(\"datos/carpeta\")",
        "fs.write(\"datos/colgado\", \"x\")",
        "fs.append(\"datos/archivo\", \"x\")",
        "fs.write(\"datos/carpeta/n.txt\", \"x\")",
        "fs.copy(\"datos/a.txt\", \"datos/colgado\")",
        "fs.remove(\"datos/carpeta/secreto.txt\")",
        "sqlite.exec(\"datos/colgado\", \"CREATE TABLE t (a)\")",
        "web.file(\"datos/archivo\")",
        // The link is outside, although it leads inside.
        "fs.remove(\"fuera/de_vuelta\")",
        "fs.read(\"/proc/self/environ\")",
        "fs.read(\"/dev/fd/0\")",
    ];
    all_refused(&attempts(&sb, &flags, &tries), &tries);
    assert!(!sb.path("fuera/nuevo.txt").exists() && !sb.path("fuera/n.txt").exists());
    assert_eq!(sb.read("fuera/secreto.txt"), "x");
    // Walking a folder does not follow the ones that lead out.
    let lines = attempts(&sb, &flags, &["map(fs.walk(\"datos\"), path.name)"]);
    assert!(lines[0].contains("a.txt") && !lines[0].contains("secreto"), "{lines:?}");
    // Not even allowing to read everything are the variables visible.
    let lines = attempts(&sb, &["--permitir=leer"], &["len(fs.read(\"datos/archivo\"))", "fs.read(\"/proc/self/environ\")"]);
    assert_eq!(lines[0], "PUDO 1");
    assert!(lines[1].contains("no puede leer"), "{lines:?}");
}

/// Two threads change a folder for a link that leads outside, and back, while others read
/// through it. Looking at the path and using it must be a single step.
#[cfg(unix)]
#[test]
fn a_race_with_a_link_is_not_won() {
    let sb = Sandbox::new();
    sb.write("fuera/a.txt", "SECRETO");
    sb.write("datos/buena/a.txt", "bien");
    std::os::unix::fs::symlink(sb.path("fuera"), sb.path("datos/mala")).unwrap();
    sb.write(
        "p.urx",
        "fijo fin = time.now() + 1500\n\
         fijo cambia = paralelo {\n\
             bucle mientras time.now() < fin {\n\
                 fs.rename(\"datos/buena\", \"datos/x\") ?? 0\n\
                 fs.rename(\"datos/mala\", \"datos/buena\") ?? 0\n\
                 fs.rename(\"datos/buena\", \"datos/mala\") ?? 0\n\
                 fs.rename(\"datos/x\", \"datos/buena\") ?? 0\n\
             }\n\
         }\n\
         fijo lectores = map(0..3, \\_i => paralelo {\n\
             dato vistos = 0\n\
             bucle mientras time.now() < fin {\n\
                 si (fs.read(\"datos/buena/a.txt\") ?? \"\") == \"SECRETO\" { vistos += 1 }\n\
                 fs.write(\"datos/buena/n.txt\", \"x\") ?? 0\n\
             }\n\
             dar vistos\n\
         })\n\
         decir sum(esperar(lectores))\nesperar(cambia)\n",
    );
    let out = ok(sb.umbrix(&["run", "--permitir=leer:datos,escribir:datos", "p.urx"]));
    assert_eq!(out, "0\n");
    assert!(!sb.path("fuera/n.txt").exists());
}

/// Answers each request with the next text, and gives back what it received.
fn answers(texts: Vec<String>) -> (u16, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let work = thread::spawn(move || {
        let mut seen = Vec::new();
        for text in texts {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            seen.push(String::from_utf8_lossy(&buf[..n]).into_owned());
            stream.write_all(text.as_bytes()).unwrap();
        }
        seen
    });
    (port, work)
}

fn redirect(to: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

#[test]
fn a_redirect_does_not_open_another_site() {
    if !has("curl") {
        return;
    }
    let sb = Sandbox::new();
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    let other = trap.local_addr().unwrap().port();
    trap.set_nonblocking(true).unwrap();
    let last = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbien";
    let (port, work) = answers(vec![redirect(&format!("http://127.0.0.1:{other}/x")), redirect("/b?c"), last.into()]);
    let flag = format!("--permitir=red:127.0.0.1:{port}");
    let url = format!("http.get(\"http://127.0.0.1:{port}/a\")");
    let lines = attempts(&sb, &[&flag], &[&url, &url]);
    assert!(lines[0].contains("no puede conectarse a 127.0.0.1"), "{lines:?}");
    assert_eq!(lines[1], "PUDO bien");
    assert!(work.join().unwrap()[2].starts_with("GET /b?c "));
    assert!(trap.accept().is_err(), "llegó al otro sitio");

    // Names of headers cannot be files, neither with permissions nor without.
    let read = format!("http.get(\"http://127.0.0.1:{port}/\", {{ \"@p.urx\": \"\" }})");
    assert!(attempts(&sb, &[&flag], &[&read])[0].contains("no sirve como nombre de una cabecera"));
    assert!(attempts(&sb, &[], &[&read])[0].contains("no sirve como nombre de una cabecera"));
}

#[test]
fn the_keys_of_a_site_are_not_for_another() {
    if !has("curl") {
        return;
    }
    let sb = Sandbox::new();
    let last = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbien".to_string();
    let send = "headers: { \"X-Api-Key\": \"SECRETA\", Accept: \"text/x\" }, body: \"dato\"";
    for flags in [vec![], vec!["--permitir=red"]] {
        let (other, theirs) = answers(vec![last.clone()]);
        let steps = vec![redirect("/dos"), redirect(&format!("http://127.0.0.1:{other}/x"))];
        let (port, ours) = answers(steps);
        let ask = format!("http.request(\"POST\", \"http://127.0.0.1:{port}/uno\", {{ {send} }}).body");
        assert_eq!(attempts(&sb, &flags, &[&ask])[0], "PUDO bien");
        let ours = ours.join().unwrap();
        assert!(ours[0].starts_with("POST /uno ") && ours[0].ends_with("dato"), "{ours:?}");
        // As browsers do: what was sent already arrived, so the rest only reads.
        assert!(ours[1].starts_with("GET /dos ") && ours[1].contains("SECRETA"), "{ours:?}");
        assert!(!ours[1].contains("dato"), "{ours:?}");
        let theirs = &theirs.join().unwrap()[0];
        assert!(theirs.starts_with("GET /x ") && theirs.contains("text/x"), "{theirs}");
        assert!(!theirs.contains("SECRETA"), "{theirs}");
    }
    // A 307 asks to send the same again.
    let again = redirect("/dos").replace("302 Found", "307 Temporary Redirect");
    let (port, work) = answers(vec![again, last]);
    let ask = format!("http.request(\"PUT\", \"http://127.0.0.1:{port}/uno\", {{ {send} }}).body");
    assert_eq!(attempts(&sb, &[], &[&ask])[0], "PUDO bien");
    let seen = work.join().unwrap();
    assert!(seen[1].starts_with("PUT /dos ") && seen[1].ends_with("dato"), "{seen:?}");
}

/// Stops the program when the test ends, however it ends.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn serve(sb: &Sandbox, flags: &[&str], port: u16) -> Server {
    let child = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .arg("run")
        .args(flags)
        .arg("p.urx")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let server = Server(child);
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return server;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("el servidor no abrió");
}

fn ask(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut out = Vec::new();
    let _ = stream.read_to_end(&mut out);
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn the_workers_of_a_server_have_the_same_limits() {
    let sb = Sandbox::new();
    sb.write("secreto.txt", "x");
    let port = free_port();
    sb.write(
        "p.urx",
        &format!(
            "accion subir(req: any) {{\n\
                 fijo f = req.files[0]\n\
                 fijo guardado = intentar(\\() => fs.rename(f.path, \"n.txt\")).error\n\
                 dar json.stringify([fs.read(f.path), intentar(\\() => fs.read(\"secreto.txt\")).error, guardado])\n\
             }}\n\
             accion engaño(_req: any) {{\n\
                 fijo r = web.html(\"\")\n\
                 r[\"file\"] = \"secreto.txt\"\n\
                 dar r\n\
             }}\n\
             web.serve({port}, {{ \"POST /\": subir, \"GET /f\": engaño }}, {{ obreros: 2 }})\n"
        ),
    );
    let _server = serve(&sb, &[&format!("--permitir=servir:{port}")], port);
    let body = "--b\r\nContent-Disposition: form-data; name=\"a\"; filename=\"a.txt\"\r\n\r\nrecibido\r\n--b--\r\n";
    let request = format!(
        "POST / HTTP/1.1\r\nHost: x\r\nContent-Type: multipart/form-data; boundary=b\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    for _ in 0..4 {
        let out = ask(port, &request);
        // It reads what it received, and nothing else.
        assert!(out.contains("[\"recibido\",\"Este programa está aislado y no puede leer 'secreto.txt'"), "{out}");
        assert!(out.contains("no puede escribir en 'n.txt'"), "{out}");
    }
    let out = ask(port, "GET /f HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(out.starts_with("HTTP/1.1 404"), "{out}");
}

#[test]
fn a_port_for_this_computer_is_not_for_the_others() {
    let sb = Sandbox::new();
    let tries = ["web.serve(65001, \\_r => 1, { direccion: \"0.0.0.0\" })"];
    let lines = attempts(&sb, &["--permitir=servir:65001"], &tries);
    assert!(lines[0].contains("para otros equipos en 0.0.0.0:65001"), "{lines:?}");
}

#[test]
fn a_program_that_spends_too_much_is_stopped() {
    let sb = Sandbox::new();
    let limited = |flag: &str, code: &str| {
        sb.write("p.urx", code);
        let started = Instant::now();
        let out = sb.umbrix(&["run", flag, "p.urx"]);
        assert!(started.elapsed() < Duration::from_secs(60), "{flag} {code}");
        (out.status.code(), lines(&out.stderr))
    };
    for code in ["bucle mientras verdadero {}", "time.sleep(600000)", "esperar(paralelo { bucle mientras verdadero {} })"] {
        let (status, error) = limited("--tiempo=700ms", code);
        assert_eq!(status, Some(124), "{error}");
        assert!(error.contains("pasó de 700ms"), "{error}");
    }
    for code in [
        "fijo l = []\nbucle mientras verdadero { push(l, \"un texto {len(l)}\") }",
        "dato t = \"abc\"\nbucle mientras verdadero { t = t + t }",
        "fijo l = paralelo {\nfijo m = {}\nbucle i en 0..100000000 { m[text(i)] = [i, i] }\n}\nesperar(l)",
    ] {
        let (status, error) = limited("--memoria=60MB", code);
        assert_eq!(status, Some(137), "{error}");
        assert!(error.contains("más de 60 MB"), "{error}");
    }
    // Giving memory back counts.
    let (status, error) = limited("--memoria=100MB", "bucle 40 { fijo _l = map(0..100000, \\i => \"texto {i}\") }");
    assert_eq!(status, Some(0), "{error}");
}

#[cfg(unix)]
#[test]
fn out_of_time_its_programs_end_too() {
    let sb = Sandbox::new();
    sb.write("p.urx", "os.run(\"sh\", [\"-c\", \"echo $$ > pid; exec sleep 300\"])");
    let out = sb.umbrix(&["run", "--tiempo=2s", "--permitir=ejecutar:sh", "p.urx"]);
    assert_eq!(out.status.code(), Some(124));
    let pid = sb.read("pid").trim().to_string();
    let alive = || std::process::Command::new("kill").args(["-0", &pid]).stderr(Stdio::null()).status().unwrap().success();
    for _ in 0..100 {
        if !alive() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("sigue vivo el proceso {pid}");
}

#[cfg(unix)]
#[test]
fn the_programs_it_starts_do_not_see_the_secrets() {
    let sb = Sandbox::new();
    sb.write("p.urx", "decir os.run(\"env\").salida");
    let run = |flags: &str| {
        let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
        ok(cmd.env("CLAVE_SECRETA", "abc").args(["run", flags, "p.urx"]).output().unwrap())
    };
    let out = run("--permitir=ejecutar:env");
    assert!(out.contains("PATH=") && !out.contains("CLAVE_SECRETA"), "{out}");
    assert!(run("--permitir=ejecutar:env,entorno:CLAVE_SECRETA").contains("CLAVE_SECRETA=abc"));
}

#[test]
fn the_flags_are_not_lost_silently() {
    let sb = Sandbox::new();
    sb.write("p.urx", "decir os.args()");
    let run = |args: &[&str]| sb.umbrix(args);
    assert!(err(run(&["run", "p.urx", "--aislado"])).contains("va antes del programa"));
    assert!(err(run(&["p.urx", "--permitir=leer"])).contains("va antes del programa"));
    assert!(err(run(&["run", "--aislado", "--permitir=lee:x", "p.urx"])).contains("'leer'"));
    assert!(err(run(&["run", "--permitir=proyecto", "p.urx"])).contains("[permisos]"));
    assert_eq!(ok(run(&["run", "p.urx", "--", "--aislado"])), "[--, --aislado]\n");
    assert_eq!(ok(run(&["--aislado", "p.urx", "a"])), "[a]\n");
}

#[test]
fn tests_run_isolated_when_asked() {
    let sb = Sandbox::new();
    sb.write("umbrix.toml", "[permisos]\nservir = [8080]\n");
    sb.write("tests/a_test.urx", "fs.write(\"nota.txt\", \"x\")\nfs.remove(\"nota.txt\")");
    // The table is for the program, not for its tests.
    ok(sb.umbrix(&["test"]));
    let out = sb.umbrix(&["test", "--aislado"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(lines(&out.stdout).contains("--permitir=escribir:nota.txt"), "{}", lines(&out.stdout));
    ok(sb.umbrix(&["test", "--permitir=escribir:.", "--cobertura"]));
}

#[test]
fn an_app_carries_its_permissions() {
    let sb = Sandbox::new();
    sb.write("umbrix.toml", "[permisos]\nleer = [\"datos\"]\ntiempo = \"5m\"\n");
    sb.write("datos/a.txt", "hola");
    sb.write("secreto.txt", "x");
    sb.write("logo.txt", "logo");
    sb.write(
        "p.urx",
        &format!(
            "{TRY}probar(\\() => fs.read(\"datos/a.txt\"))\nprobar(\\() => fs.read(\"secreto.txt\"))\n\
             probar(\\() => fs.read(path.join(os.env(\"UMBRIX_BUNDLE_DIR\"), \"logo.txt\")))\n"
        ),
    );
    let check = |command: &[&str], name: &str| {
        let name = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
        ok(sb.umbrix(&[command, &["p.urx", "-o", &name]].concat()));
        lines(&sb.command(sb.path(&name)).output().unwrap().stdout)
    };
    let out = check(&["bundle", "--asset", "logo.txt"], "app");
    assert_eq!(out, "PUDO hola\nEste programa está aislado y no puede leer 'secreto.txt'\nPUDO logo\n");
    // The native compiler cannot enforce them, so it is not used.
    assert!(check(&["build"], "app2").contains("no puede leer 'secreto.txt'"));
    let out = check(&["bundle", "--permitir=leer:secreto.txt"], "app3");
    assert!(out.contains("no puede leer 'datos/a.txt'\nPUDO x"), "{out}");
    let out = sb.umbrix(&["bundle", "--permitir=ler", "p.urx", "-o", "no"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(fs::metadata(sb.path("no")).is_err());
}
