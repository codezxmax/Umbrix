//! The libraries that work alone (files, images, formats and sciences), seen from outside:
//! the command that converts data, the same tests in Node, and other programs reading what
//! they write.

mod sandbox;

use sandbox::{has, ok, repo, Sandbox};
use std::fs;

#[test]
fn data_goes_from_one_format_to_another() {
    let sb = Sandbox::new();
    // From Windows, with semicolons and in its own encoding.
    let csv = "Nombre;Edad;Código\r\nAna Ñandú;30;007\r\n\"Leo; el \"\"grande\"\"\";41;012\r\n";
    let latin: Vec<u8> = csv.chars().map(|c| c as u8).collect();
    fs::write(sb.path("mis datos.csv"), latin).unwrap();
    let mut from = "mis datos.csv".to_string();
    for to in ["uno.xlsx", "dos.yaml", "tres.sqlite", "cuatro.xml", "cinco.md", "seis.jsonl", "siete.json"] {
        let out = ok(sb.umbrix(&["convertir-datos", &from, to]));
        assert!(out.contains("2 filas"), "{to}: {out}");
        from = to.to_string();
    }
    assert_eq!(
        sb.read("siete.json"),
        "[\n  {\"Nombre\":\"Ana Ñandú\",\"Edad\":30,\"Código\":\"007\"},\n  {\"Nombre\":\"Leo; el \\\"grande\\\"\",\"Edad\":41,\"Código\":\"012\"}\n]\n"
    );
}

#[test]
fn conversions_do_not_replace_files_by_surprise() {
    let sb = Sandbox::new();
    sb.write("a.csv", "x,y\n1,2\n");
    sb.write("b.json", "importante");
    let refused = |args: &[&str], says: &str| {
        let out = sb.umbrix(&[&["convertir-datos"], args].concat());
        assert_eq!(out.status.code(), Some(1));
        let shown = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(shown.contains(says), "{shown}");
    };
    refused(&["a.csv", "b.json"], "Ya existe 'b.json'");
    assert_eq!(sb.read("b.json"), "importante");
    ok(sb.umbrix(&["convertir-datos", "a.csv", "b.json", "--reemplazar"]));
    assert_eq!(sb.read("b.json"), "[\n  {\"x\":1,\"y\":2}\n]\n");
    refused(&["nada.csv", "c.json"], "No existe");
    refused(&["a.csv", "c.docx"], "No conozco el formato 'docx'");
    assert_eq!(sb.umbrix(&["convertir-datos", "a.csv"]).status.code(), Some(2));
    assert!(ok(sb.umbrix(&["convertir-datos", "--ayuda"])).contains("--separador"));
}

#[test]
fn the_libraries_do_the_same_in_node() {
    if !has("node") {
        return;
    }
    let sb = Sandbox::new();
    let names = [
        "bytes", "zip", "excel", "qr", "yaml", "xml", "markdown", "html_lectura", "agenda", "validar", "lenguaje",
        "ciencias",
    ];
    for name in names {
        let program = repo().join(format!("tests/{name}_test.urx"));
        let js = sb.path(&format!("{name}.js"));
        ok(sb.umbrix(&["build", "--node", program.to_str().unwrap(), "-o", js.to_str().unwrap()]));
        // Some of them use the folder `tests`.
        fs::create_dir_all(sb.path("tests")).unwrap();
        let out = sb.command("node").arg(&js).output().unwrap();
        let shown = String::from_utf8_lossy(&out.stdout);
        let failed: Vec<&str> = shown.lines().filter(|l| l.contains("[FAIL]")).collect();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && failed.is_empty(), "{name}: {failed:?} {errors}");
    }
}

#[test]
fn an_isolated_program_cannot_read_bytes_of_others() {
    let sb = Sandbox::new();
    sb.write("secreto.bin", "clave");
    sb.write("main.urx", "decir bytes.a_texto(bytes.leer(\"secreto.bin\"))\n");
    let out = sb.umbrix(&["run", "--aislado", "main.urx"]);
    assert!(!out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("clave"));
    sb.write("main.urx", "bytes.escribir(\"nuevo.bin\", [1, 2])\n");
    assert!(!sb.umbrix(&["run", "--aislado", "main.urx"]).status.success());
    assert!(!sb.path("nuevo.bin").exists());
}

#[test]
fn other_programs_read_what_the_libraries_write() {
    let Some(python) = ["python3", "python"].into_iter().find(|p| has(p)) else {
        return;
    };
    let sb = Sandbox::new();
    sb.run(
        r#"
usar "std/zip"
usar "std/audio"
usar "std/xml"
usar "std/qr"
zip_nuevo().agregar("ñ/a.txt", "hola 😀").agregar("ceros.bin", bytes.nuevo(100000)).guardar("z.zip")
audio_nuevo(8000, 2).tono(440, 0.5).guardar("s.wav")
fs.write("x.xml", xml_escribir(xml_de_datos("libro", { titulo: "Tú & <yo>", autor: ["A", "B"] })))
bytes.escribir("c.gz", bytes.comprimir("uno dos", "gzip"))
qr_crear("hola").guardar("q.png")
bytes.escribir("i.png", imagen.codificar(bytes.nuevo(400, 200), 10, 10, "png"))
"#,
    );
    let script = r#"
import zipfile, wave, gzip, zlib, struct, xml.etree.ElementTree as e
z = zipfile.ZipFile("z.zip")
assert z.testzip() is None and z.read("\u00f1/a.txt").decode() == "hola \U0001F600" and len(z.read("ceros.bin")) == 100000
w = wave.open("s.wav")
assert (w.getnchannels(), w.getframerate(), w.getnframes()) == (2, 8000, 4000)
x = e.parse("x.xml").getroot()
assert x.find("titulo").text == "T\u00fa & <yo>" and len(x.findall("autor")) == 2
assert gzip.open("c.gz").read() == b"uno dos"
for name in ("q.png", "i.png"):
    d = open(name, "rb").read(); p = 8; data = b""
    while p < len(d):
        n, kind = struct.unpack(">I4s", d[p:p + 8]); body = d[p + 8:p + 8 + n]
        assert struct.unpack(">I", d[p + 8 + n:p + 12 + n])[0] == zlib.crc32(kind + body)
        data += body if kind == b"IDAT" else b""; p += 12 + n
    assert zlib.decompress(data)
print("bien")
"#;
    let out = sb.command(python).args(["-c", script]).output().unwrap();
    assert_eq!(ok(out).trim(), "bien");
}
