//! `umbrix auditar`: what it finds, what it does not invent, and how it says it.

mod sandbox;

use sandbox::*;

/// Code and line of each finding, in the order of the report.
fn found(sb: &Sandbox) -> Vec<String> {
    let out = sb.umbrix(&["auditar", "--json"]);
    let text = lines(&out.stdout);
    assert!(text.starts_with("{\"version\":1,"), "{text}\n{}", lines(&out.stderr));
    assert!(text.contains("\"sin_revisar\":[]"), "{text}");
    let field = |item: &str, name: &str| {
        let rest = item.split_once(&format!("\"{name}\":")).unwrap().1;
        rest.split([',', '}']).next().unwrap().trim_matches('"').to_string()
    };
    let findings = text.split_once("\"hallazgos\":[").unwrap().1;
    let all: Vec<String> = findings
        .split("{\"codigo\"")
        .skip(1)
        .map(|i| {
            let i = format!("\"codigo\"{i}");
            format!("{} {}:{} {}", field(&i, "nivel"), field(&i, "archivo"), field(&i, "linea"), field(&i, "codigo"))
        })
        .collect();
    let has_serious = all.iter().any(|f| f.starts_with("grave"));
    assert_eq!(out.status.code(), Some(i32::from(has_serious)), "{all:?}");
    all
}

#[track_caller]
fn check(code: &str, expected: &[&str]) {
    let sb = Sandbox::new();
    let imports = "usar \"std/web\"; usar \"std/html\"; usar \"std/sql\"; usar \"std/interop\"; usar \"std/comando\"; usar \"std/auth\"; usar \"std/session\"; usar \"std/tabla\"; usar \"std/router\"; usar \"std/ui\"\n";
    sb.write("p.urx", &format!("{imports}{code}"));
    let found: Vec<String> = found(&sb).iter().map(|f| f.replace("p.urx:", "")).collect();
    assert_eq!(found, expected, "{code}");
}

#[test]
fn data_of_a_visitor_is_followed_to_where_it_does_harm() {
    for (code, expected) in [
        ("accion a(req) => sqlite.query(\"x\", \"SELECT * FROM t WHERE a = '{req.query.x}'\")", "grave 2 SEG-SQL"),
        ("accion a(req) => web.html(\"<p>\" + req.body + \"</p>\")", "grave 2 SEG-HTML"),
        ("accion a(req) => pagina_html(\"t\", \"<p>{req.query.x}</p>\")", "grave 2 SEG-HTML"),
        ("accion a(req) => web.html(ui_card(\"t\", req.query.x))", "grave 2 SEG-HTML"),
        ("accion a(req) => html_confiable(req.query.x)", "grave 2 SEG-HTML"),
        ("accion a(req) => web.html(\"<a href=\\\"{web.escape(req.query.x)}\\\">\")", "grave 2 SEG-HTML"),
        ("accion a(req) => web.html(\"<script>x = '{web.escape(req.query.x)}'</script>\")", "grave 2 SEG-HTML"),
        ("accion a(req) => web.html(\"<p class={web.escape(req.query.x)}>\")", "grave 2 SEG-HTML"),
        ("accion a(req) => shell_run(\"ls \" + req.query.x)", "grave 2 SEG-ORDEN"),
        ("accion a(req) => os.run(\"sh\", [\"-c\", \"ls {req.query.x}\"])", "grave 2 SEG-ORDEN"),
        ("accion a(req) => os.run(req.query.x, [])", "grave 2 SEG-PROGRAMA"),
        ("accion a(req) => puente js \"f({req.query.x})\"", "grave 2 SEG-CODIGO"),
        ("accion a(req) => externo.codigo(\"js\", \"f({req.query.x})\")", "grave 2 SEG-CODIGO"),
        ("accion a(req) => externo.modulo(\"python\", req.query.x)", "grave 2 SEG-CODIGO"),
        ("accion a(req) => py_run(req.body)", "grave 2 SEG-CODIGO"),
        ("accion a(req) => web.file(\"publico/\" + req.params[\"*\"])", "grave 2 SEG-RUTA"),
        ("accion a(req) => fs.write(path.join(\"datos\", req.query.x), \"\")", "grave 2 SEG-RUTA"),
        ("accion a(req) => redirigir(req.query.volver)", "aviso 2 SEG-DESTINO"),
        ("accion a(req) => redirigir(\"/\" + req.query.volver)", "aviso 2 SEG-DESTINO"),
        ("accion a(req) => http.get(req.query.url)", "aviso 2 SEG-URL"),
        ("accion a(req) => regex.find_all(req.query.x, \"abc\")", "aviso 2 SEG-PATRON"),
        ("accion a(req) => con_cabecera(web.text(\"\"), req.query.x, \"1\")", "aviso 2 SEG-CABECERA"),
        ("accion a(req) => os.run(\"git\", [\"log\", req.query.x])", "aviso 2 SEG-OPCION"),
        ("accion a(req) => sql\"INSERT INTO p VALUES ({req.form.clave})\".ejecutar(\"x\")", "grave 2 SEG-CLAVE"),
        ("accion a(req) => fs.append(\"claves.txt\", web.form(req.body).password)", "grave 2 SEG-CLAVE"),
        // Handlers whose parameter has another name, by where they are used.
        ("web.serve(1, { \"GET /\": \\p => web.html(p.query.x) })", "grave 2 SEG-HTML"),
        ("accion a(p) => web.html(p.query.x)\nfijo r = router_nuevo()\nrouter_get(r, \"/\", a)", "grave 2 SEG-HTML"),
        ("accion m(_c, t) => sqlite.exec(\"x\", t)\nfijo r = router_nuevo()\nrouter_ws(r, \"/\", { mensaje: m })", "grave 2 SEG-SQL"),
        // Through variables, structures, loops and other actions.
        ("accion a(req) {\n    dato s = \"\"\n    bucle k, v en web.form(req.body) { s += \"<li>{v}</li>\" }\n    dar web.html(s)\n}", "grave 5 SEG-HTML"),
        ("accion a(req) {\n    fijo m = { titulo: req.query.x, fijo_: \"y\" }\n    dar web.html(m.titulo)\n}", "grave 4 SEG-HTML"),
        ("accion a(req) {\n    fijo l = []\n    push(l, req.query.x)\n    dar web.html(join(l, \"\"))\n}", "grave 5 SEG-HTML"),
        ("accion c(x) => \"<b>{x}</b>\"\naccion b(x) => c(x)\naccion a(req) => web.html(b(req.query.x))", "grave 4 SEG-HTML"),
        ("accion c(x) => web.html(x)\naccion b(x) { dar c(x) }\naccion a(req) => b(req.query.x)", "grave 2 SEG-HTML"),
        ("accion a(req) {\n    fijo d = json.parse(req.body) ?? { q: \"\" }\n    dar web.html(d.q)\n}", "grave 4 SEG-HTML"),
        ("accion a(req) => web.html(si req.query.x == \"1\" { \"a\" } sino { req.query.x })", "grave 2 SEG-HTML"),
        ("accion a(req) => web.html(segun req.method { \"GET\" => req.query.x, _ => \"\" })", "grave 2 SEG-HTML"),
        // Other sources.
        ("web.html(http.get(\"https://a.cl\"))", "grave 2 SEG-HTML"),
        ("web.html(join(map(sqlite.query(\"x\", \"SELECT 1\"), \\n => \"<li>{n.t}</li>\"), \"\"))", "aviso 2 SEG-HTML"),
        ("web.html(\"<p>{json.parse(fs.read(\"a.json\")).x}</p>\")", "aviso 2 SEG-HTML"),
        ("shell_run(\"ls {os.args()[0]}\")", "aviso 2 SEG-ORDEN"),
    ] {
        check(code, &[expected]);
    }
}

#[test]
fn what_is_well_done_says_nothing() {
    for code in [
        "accion a(req) => web.html(html\"<p title=\\\"{req.query.x}\\\">{req.query.y}</p>\")",
        "accion a(req) => web.html(\"<p>{web.escape(req.query.x)}</p>\")",
        "accion a(req) => web.html(ui_card(req.query.x, html\"<p>{req.query.y}</p>\"))",
        "accion a(req) => web.html(join(map(split(req.body, \",\"), web.escape), \"<br>\"))",
        "accion a(req) => web.html(\"<a href=\\\"/n/{web.escape(req.query.x)}\\\">\")",
        "accion a(req) => sql\"SELECT * FROM t WHERE a = {req.query.x}\".consultar(\"x\")",
        "accion a(req) => sql_query(\"x\", sql\"SELECT {sql_nombre(req.query.c, [\"a\"])} FROM t\")",
        "accion a(req) => sqlite.query(\"x\", \"SELECT * FROM t WHERE a = ?\", [req.query.x])",
        "accion a(req) => sqlite.query(\"x\", \"SELECT * FROM t WHERE a = {int(req.query.x)}\")",
        "accion a(req) => base_datos(\"x\").consultar(sql\"SELECT * FROM t WHERE a = {req.query.x}\")",
        "accion a(req) => comando\"grep -e {req.query.x} -- {req.query.y}\".ejecutar(req.body)",
        "accion a(req) => os.run(\"git\", [\"log\", \"--\", req.query.x])",
        "accion a(req) => os.run(\"git\", [\"log\", \"--author={req.query.x}\"])",
        "accion a(req) => os.run(\"sh\", [\"-c\", \"ls \\\"$1\\\"\", \"sh\", req.query.x])",
        "accion a(req) => py_run(\"print({py_valor(req.query.x)})\")",
        "accion a(req) => web.file(ruta_segura(\"publico\", req.query.x) ?? \"no.html\")",
        "accion a(req) => fs.read(\"notas/{crypto.sha256(req.query.x)}.txt\")",
        "accion a(req) => fs.copy(req.files[0].path, \"subidas/{crypto.uuid()}.png\")",
        "accion a(req) => redirigir(destino_local(req.query.volver))",
        "accion a(req) => redirigir(\"/notas/{req.query.x}\")",
        "accion a(req) => http.get(\"https://api.cl/buscar?q={req.query.x}\")",
        "accion a(req) => web.json({ x: req.query.x })",
        "accion a(req) => \"Hola {req.query.x}\"",
        "accion a(req) => web.status(404, \"No existe {req.path}\")",
        "accion a(req) => auth_registrar(\"u.json\", req.form.usuario, req.form.clave)",
        "accion a(req) => sql\"UPDATE p SET clave = {auth_hash(req.form.clave)}\".ejecutar(\"x\")",
        "accion a(req) => web.html(\"<p>{req.ip} {req.method} {len(req.body)} {time.now()}</p>\")",
        // Checked against a list, or with an expression.
        "accion a(req) {\n    fijo o = req.query.o\n    si !contains([\"a\", \"b\"], o) => dar 1\n    dar sqlite.query(\"x\", \"SELECT * FROM t ORDER BY {o}\")\n}",
        "accion a(req) {\n    fijo n = req.query.n\n    si !regex.is_match(\"^[a-z]+$\", n) => dar 1\n    dar fs.read(\"{n}.txt\")\n}",
        // Pages and queries kept in files of the program.
        "web.html(fs.read(\"pagina.html\"))",
        "sqlite.exec(\"x\", fs.read(\"esquema.sql\"))",
        // In the console, choosing files is what a program is for.
        "fs.read(os.args()[0])",
        "decir \"Hola {input()}\"",
        "fijo clave = input(\"Clave: \")",
        "fijo TOKEN = os.env(\"TOKEN\") ?? \"\"",
        "fijo clave_api = \"tu-clave-aqui-1234\"",
        "accion a(req) => con_cookie(web.text(\"\"), \"s\", \"x\", segura: verdadero)",
        "accion a(req) => sin_cookie(web.text(\"\"), \"s\")",
        "web.serve(1, {}, { cors: [\"https://a.cl\"], direccion: \"127.0.0.1\" })",
        // Without sessions there is nothing to forge.
        "web.html(\"<form method=post action=/a></form>\")",
    ] {
        check(code, &[]);
    }
}

#[test]
fn settings_and_secrets_are_looked_at() {
    let session = "accion e(_req) => con_cookie(web.text(\"\"), \"s\", \"x\", segura: verdadero)\n";
    for (code, expected) in [
        ("fijo TOKEN = \"a8Kd92LmQ0zX71bVnT3e\"".to_string(), vec!["grave 2 SEG-SECRETO"]),
        ("fijo m = { api_key: \"a8Kd92LmQ0zX71bVnT3e\" }".into(), vec!["grave 2 SEG-SECRETO"]),
        ("fijo clave_api = os.env(\"X\") ?? \"a8Kd92LmQ0zX71bVnT3e\"".into(), vec!["grave 2 SEG-SECRETO"]),
        ("http.get(\"https://a.cl\", { Authorization: \"ghp_16C7e42F292c6912E7710c838347Ae178B4a\" })".into(), vec!["grave 2 SEG-SECRETO"]),
        ("con_cookie(web.text(\"\"), \"s\", \"x\")".into(), vec!["aviso 2 SEG-COOKIE"]),
        ("con_cookie(web.text(\"\"), \"s\", \"x\", 30, falso)".into(), vec!["aviso 2 SEG-COOKIE"]),
        ("web.serve(1, {}, { cors: \"*\" })".into(), vec!["aviso 2 SEG-CORS"]),
        (format!("{session}fijo o = {{ cors: [\"*\"] }}\nweb.serve(1, {{}}, o)"), vec!["grave 3 SEG-CORS"]),
        ("web.serve(1, {}, { direccion: \"0.0.0.0\" })".into(), vec!["aviso 2 SEG-RED"]),
        ("web.serve(1, {}, { direccion: \"0.0.0.0\", proxy: verdadero })".into(), vec![]),
        (format!("{session}web.html(html\"<form method='post' action='/a'><button>x</button></form>\")"), vec!["aviso 3 SEG-CSRF"]),
        (format!("{session}web.html(html\"<form method='post' action='/entrar'><input type='password'></form>\")"), vec![]),
        (format!("{session}accion f(req) => web.html(html\"<form method='post'>{{csrf_html(\"t\")}}</form>\")"), vec!["aviso 3 SEG-CSRF"]),
        (format!("{session}accion f(req) => web.html(html\"<form method='post'>{{csrf_html(\"t\")}}</form>\")\naccion g(req) => csrf_valido(req, \"t\")"), vec![]),
    ] {
        check(&code, &expected);
    }
}

#[test]
fn a_project_is_followed_through_its_files() {
    let sb = Sandbox::new();
    sb.write("src/datos.urx", "accion buscar(x) => sqlite.query(\"n.db\", \"SELECT * FROM t WHERE a = '{x}'\")\naccion _nadie_la_usa(x) => sqlite.query(\"n.db\", x)");
    sb.write("src/main.urx", "usar \"datos\"\nusar \"pk\"\nweb.serve(1, { \"GET /\": \\req => json.stringify(buscar(req.query.x)), \"GET /b\": \\req => del_paquete(req.query.x) })");
    // The code of the packages is not of the person, but what it does with their data is.
    sb.write(".umbrix_modules/pk/lib.urx", "accion del_paquete(x) => web.html(x)\nfijo TOKEN = \"a8Kd92LmQ0zX71bVnT3e\"");
    sb.write("umbrix.toml", "[project]\nname = \"x\"\n\n[dependencies]\npk = \"github:a/pk\"\n");
    assert_eq!(found(&sb), ["grave src/datos.urx:1 SEG-SQL", "grave src/main.urx:3 SEG-HTML", "aviso umbrix.toml:5 SEG-PAQUETE"]);
    let commit = "0123456789abcdef0123456789abcdef01234567";
    sb.write("umbrix.lock", &format!("[[paquete]]\nnombre = \"pk\"\norigen = \"github:a/pk\"\ncommit = \"{commit}\"\n"));
    assert_eq!(found(&sb).len(), 2);

    let out = sb.umbrix(&["auditar", "src"]);
    let text = lines(&out.stdout);
    // The whole way, what it means, and the line already fixed.
    for part in [
        "GRAVE  SEG-SQL  src/datos.urx:1:21",
        "src/main.urx:3  se lee 'query'",
        "src/main.urx:3  pasa a buscar()",
        "src/datos.urx:1  llega a sqlite.query()",
        "Por qué importa:",
        "sql\"SELECT * FROM t WHERE a = {x}\".consultar(\"n.db\")",
        "2 archivo(s) revisados: 2 grave(s), 0 aviso(s)",
    ] {
        assert!(text.contains(part), "falta «{part}» en:\n{text}");
    }
}

#[test]
fn a_finding_is_accepted_only_with_a_reason() {
    let sb = Sandbox::new();
    let line = "fs.read(req.query.x)";
    let with = |before: &str, after: &str| {
        sb.write("p.urx", &format!("accion a(req) {{\n{before}\n    {line}{after}\n}}\n"));
        let out = sb.umbrix(&["auditar", "p.urx"]);
        (out.status.code(), lines(&out.stdout))
    };
    for (before, after) in [
        ("    # auditar: acepto SEG-RUTA porque es para mi propio equipo", ""),
        ("", "    # auditar: acepto SEG-RUTA porque es para mi propio equipo"),
    ] {
        let (code, text) = with(before, after);
        assert_eq!(code, Some(0), "{text}");
        assert!(text.contains("1 aceptado(s)"), "{text}");
    }
    let (code, text) = with("    # auditar: acepto SEG-RUTA", "");
    assert!(code == Some(1) && text.contains("falta decir por qué"), "{text}");
    let (code, _) = with("    # auditar: acepto SEG-SQL porque es para mi propio equipo", "");
    assert_eq!(code, Some(1));
    let (code, text) = with("    # auditar: acepto SEG-RUTAS porque es para mi propio equipo", "");
    assert!(code == Some(1) && text.contains("no es un código"), "{text}");
    // A text is not a comment.
    let (code, _) = with("    decir \"# auditar: acepto SEG-RUTA porque es para mi equipo\"", "");
    assert_eq!(code, Some(1));
}

#[test]
fn odd_projects_do_not_break_it() {
    let sb = Sandbox::new();
    assert!(err(sb.umbrix(&["auditar"])).contains("No hay programas"));
    assert!(err(sb.umbrix(&["auditar", "nada"])).contains("No existe 'nada'"));
    assert!(err(sb.umbrix(&["auditar", "--jsn"])).contains("Uso: umbrix auditar"));
    // One that cannot be read says so, and the others are still looked at.
    sb.write("roto.urx", "fijo = 1");
    sb.write("con espacios ñ 🚀.urx", "accion a(req) => web.html(req.body)");
    let out = sb.umbrix(&["auditar"]);
    let text = lines(&out.stdout);
    assert_eq!(out.status.code(), Some(1));
    assert!(text.contains("No se pudo revisar roto.urx") && text.contains("con espacios ñ 🚀.urx:1"), "{text}");
    // Actions that call each other, modules that import each other, and a lot of nesting.
    let sb = Sandbox::new();
    sb.write("a.urx", "usar \"b\"\naccion x(p) => y(p)\naccion z(p) => si len(p) > 9 { z(p) } sino { x([p, z(p)]) }");
    sb.write("b.urx", "usar \"a\"\naccion y(p) => si p == \"\" { web.html(p) } sino { x(p + \"a\") }\naccion h(req) => x(req.body)");
    assert_eq!(found(&sb), ["grave b.urx:2 SEG-HTML"]);
    let deep = format!("accion a(req) => web.html({}req.body{})", "upper(".repeat(300), ")".repeat(300));
    sb.write("a.urx", &deep);
    sb.write("b.urx", "decir 1");
    assert_eq!(found(&sb), ["grave a.urx:1 SEG-HTML"]);
}

/// What comes with Umbrix is an example of how to do things.
#[test]
fn umbrix_itself_is_clean() {
    let sb = Sandbox::new();
    for folder in ["examples", "std", "crates/umbrix-cli/plantillas", "compiler", "site/ejemplos"] {
        let folder = repo().join(folder);
        let text = ok(sb.umbrix(&["auditar", folder.to_str().unwrap()]));
        assert!(text.contains("0 grave(s), 0 aviso(s)"), "{text}");
    }
}

#[test]
fn a_note_counts_where_the_data_enters_a_module() {
    let sb = Sandbox::new();
    sb.write("lector.urx", "accion leer(ruta: text) => fs.read(ruta)\n");
    let app = |note: &str| format!("usar \"lector\"\nweb.serve(80, \\req {{\n    {note}\n    dar leer(req.query.x)\n}})\n");
    sb.write("app.urx", &app(""));
    let out = sb.umbrix(&["auditar", "."]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("lector.urx:1"));
    sb.write("app.urx", &app("# auditar: acepto SEG-RUTA porque es para mi propio equipo"));
    let out = ok(sb.umbrix(&["auditar", "."]));
    assert!(out.contains("0 grave(s), 0 aviso(s), 1 aceptado(s)"), "{out}");
}
