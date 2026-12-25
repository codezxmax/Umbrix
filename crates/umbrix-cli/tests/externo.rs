//! Libraries of Python, JavaScript and C used from a program.

use std::fs;
use std::process::Command;

mod sandbox;
use sandbox::*;

fn python() -> Option<&'static str> {
    ["python", "python3"].into_iter().find(|p| {
        Command::new(p)
            .args(["-c", "import sys; sys.exit(sys.version_info < (3, 8))"])
            .status()
            .is_ok_and(|s| s.success())
    })
}

#[test]
fn python_libraries_work_like_modules() {
    if python().is_none() {
        return;
    }
    let sb = Sandbox::new();
    sb.write("mio/util.py", "import vecino\ndef doble(x): return x * 2\nclass Caja:\n    def __init__(self, n=0): self.n = n; self.lista = [1]\n    def __add__(self, o): return Caja(self.n + o)\n    def __gt__(self, o): return [self.n > o]\n    def __str__(self): return 'Caja %d' % self.n\n    def __enter__(self): self.n = 100; return self\n    def __exit__(self, *a): self.n = -1\n");
    sb.write("mio/vecino.py", "");
    // It must never run: nobody asked for it.
    sb.write("json.py", "raise Exception('json.py de la carpeta')\n");
    let out = sb.run(
        r#"usar python "statistics"
usar python "builtins" como py
usar python "json" como js
usar python "datetime" como fechas
usar python "./mio/util.py" como util
usar "std/interop"
decir statistics.mean([1, 2, 3, 6])
decir js.dumps({ a: [1, 2.0, nulo, verdadero, "ñ🎉"] }, ensure_ascii: falso)
decir js.loads("[9007199254740993, 1.0, 1e3]")
decir util.doble("ab")
fijo c = util.Caja(n: 5)
decir c
decir "{c + 1} {[c]}"
c.n = 7
c.lista.append(2)
decir [c.n, c.lista, (c > 3)[0]]
decir py.sorted(["bb", "a", "ccc"], key: \x => len(x), reverse: verdadero)
fijo d = py.dict([["x", 1]])
decir d
bucle i, letra en py.reversed("abc") { decir "{i}{letra}" }
decir externo.valor(py.set([3]))
decir fechas.date(2026, 12, 25)
decir fechas.date(2026, 12, 25).__sub__(externo.fecha("2026-12-24")).days
decir py.bytes([1, 255])
decir py.len(bytes.de_texto("ñ"))
decir py.isinstance(externo.tupla([1]), py.tuple)
decir py.list("abcdef")[1] + py.str("abcdef")[2]
decir externo.valor(py.memoryview(bytes.de_lista([1, 2, 3]))[1..3])
decir externo_con(c, \x => x.n) + c.n
fijo mapa = py.dict.fromkeys([1, 2], "v")
decir mapa[2]
decir [c] == [c]
decir c == nulo
decir json.stringify({ n: py.abs(-3) })
"#,
    );
    assert_eq!(
        out,
        "3\n{\"a\": [1, 2.0, null, true, \"ñ🎉\"]}\n[9007199254740993, 1, 1000]\nabab\nCaja 5\nCaja 6 [Caja 5]\n[7, [1, 2], true]\n[ccc, bb, a]\n{ x: 1 }\n0c\n1b\n2a\n[3]\n2026-12-25\n1\n<bytes 2: 01 ff>\n2\ntrue\nbc\n[2, 3]\n99\nv\ntrue\nfalse\n{\"n\":3}\n"
    );
}

#[test]
fn errors_of_python_say_what_and_where() {
    if python().is_none() {
        return;
    }
    let sb = Sandbox::new();
    sb.write("mal.py", "def f():\n    return 1 / 0\ndef llama(g): return g()\n");
    let out = sb.run(
        r#"usar python "./mal.py" como mal
usar python "builtins" como py
accion error(f: accion()) -> text => intentar(f).error
decir contains(error(\() => mal.f()), "mal.py, línea 2")
decir starts_with(error(\() => mal.f()), "Python: ZeroDivisionError: ")
decir error(\() => mal.llama(\() => fallar("la mía")))
decir error(\() => py.int("9223372036854775808"))
decir error(\() => externo.modulo("python", "no_existe_esta.x"))
decir error(\() => externo.modulo("python", "a; import os"))
decir error(\() => externo.modulo("ruby", "x"))
decir error(\() => json.stringify(py.object()))
decir error(\() => py.len(canal.crear()))
decir error(\() => mal.f.nada)
"#,
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[..4], ["true", "true", "la mía", "El entero 9223372036854775808 no cabe en un 'int' de Umbrix"]);
    assert!(lines[4].starts_with("Falta la biblioteca 'no_existe_esta' de Python."), "{}", lines[4]);
    assert!(lines[4].contains("umbrix add python:no_existe_esta") && lines[4].contains("-m pip install"), "{}", lines[4]);
    assert!(lines[5].contains("no es el nombre de una biblioteca"), "{}", lines[5]);
    assert!(lines[6].contains("Puede con \"python\" y \"js\""), "{}", lines[6]);
    assert!(lines[7].contains("externo.valor(x)"), "{}", lines[7]);
    assert!(lines[8].contains("'canal' no se puede pasar a Python"), "{}", lines[8]);
    assert!(lines[9].contains("AttributeError"), "{}", lines[9]);
    // Without the program itself, the message says how to get it.
    sb.write("main.urx", "usar python \"math\" como m\ndecir m.pi\n");
    let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
    let e = err(cmd.args(["run", "main.urx"]).env("UMBRIX_PYTHON", "python-que-no-existe").output().unwrap());
    assert!(e.contains("No se encontró Python 3 en este equipo. Instálalo con '"), "{e}");
}

#[test]
fn what_a_library_prints_does_not_mix_with_the_answers() {
    if python().is_none() {
        return;
    }
    let sb = Sandbox::new();
    sb.write(
        "ruido.py",
        "import atexit, os, sys\natexit.register(lambda: print('adiós'))\n\
         def f():\n    print('uno'); sys.stdout.write('dos'); os.write(1, b'por debajo\\n')\n    \
         try: input()\n    except EOFError: print(' sin teclado')\n    return 5\n",
    );
    sb.write("main.urx", "usar python \"./ruido.py\" como ruido\ndecir \"antes\"\ndecir ruido.f()\n");
    let out = sb.umbrix(&["run", "main.urx"]);
    assert_eq!(lines(&out.stderr), "por debajo\n");
    assert_eq!(ok(out), "antes\nuno\ndos sin teclado\n5\nadiós\n");
}

#[test]
fn tasks_and_threads_take_turns_with_python() {
    if python().is_none() {
        return;
    }
    let sb = Sandbox::new();
    let out = sb.run(
        r#"usar python "builtins" como py
usar python "concurrent.futures" como futuros
fijo caja = py.set([1])
fijo tareas = map(0..4, \n => paralelo { caja.add(n); dar py.sum([n, 1]) })
decir esperar(tareas)
decir len(caja)
# Una acción que llama Python espera a una tarea que también usa Python.
accion lejos(x) {
    fijo tarea = paralelo { dar py.abs(x) }
    dar esperar(tarea)
}
decir py.list(py.map(lejos, [-1, -2]))
decir py.sorted(futuros.ThreadPoolExecutor(3).map(\x => x * x, [1, 2, 3]))
dato total = 0
fijo sumar = \x { total += x }
bucle x en py.range(4) { sumar(x) }
py.list(py.map(sumar, [10, 20]))
decir total
"#,
    );
    assert_eq!(out, "[1, 2, 3, 4]\n4\n[1, 2]\n[1, 4, 9]\n36\n");
}

#[test]
fn a_dead_process_is_an_error_and_not_the_end() {
    if python().is_none() {
        return;
    }
    let sb = Sandbox::new();
    let out = sb.run(
        "usar python \"os\" como so\ndecir intentar(\\() => so._exit(4)).error\ndecir intentar(\\() => so.getpid()).error\n\
         usar python \"math\" como m\ndecir m.sqrt(16)\nexterno.cerrar(\"python\")\nexterno.cerrar(\"js\")\n",
    );
    assert_eq!(
        out,
        "Python se cerró de repente en medio de una llamada (código 4)\nEste objeto ya no existe: el proceso de Python terminó\n4\n"
    );
}

#[test]
fn javascript_libraries_work_like_modules() {
    if !has("node") {
        return;
    }
    let sb = Sandbox::new();
    sb.write("node_modules/saludos/package.json", "{\"name\": \"saludos\", \"main\": \"i.js\"}");
    sb.write("node_modules/saludos/i.js", "exports.hola = (n, o) => `hola ${n}${o?.signo ?? ''}`;\nconsole.log('cargado');");
    sb.write("node_modules/moderno/package.json", "{\"name\": \"moderno\", \"type\": \"module\", \"exports\": {\"import\": \"./i.js\"}}");
    sb.write("node_modules/moderno/i.js", "export default function doble(x) { return x * 2; }");
    sb.write(
        "mio.js",
        "exports.Persona = class { constructor(n) { this.n = n; } saluda() { return 'soy ' + this.n; } };\n\
         exports.lento = async (n) => { await new Promise((r) => setTimeout(r, 5)); return n * 2; };\n\
         exports.contador = () => ({ n: 0, sube() { return ++this.n; } });\n\
         exports.eco = (x) => x;\n\
         exports.falla = async () => {\n  throw new RangeError('uy'); };\n\
         exports.pares = function* () { yield 1; yield { a: 2 }; };\n\
         exports.enorme = 1n << 70n;\n\
         exports.sucio = () => { require('fs').writeSync(1, 'por debajo\\n'); return 1; };\n",
    );
    let out = sb.run(
        r#"usar js "saludos"
usar js "moderno" como doble
usar js "./mio.js" como mio
usar js "globalThis" como g
accion error(f: accion()) -> text => intentar(f).error
decir saludos.hola("Ana", signo: "!")
decir doble(4)
decir mio.Persona("Ana").saluda()
decir mio.lento(21)
fijo c = mio.contador()
c.sube()
decir c.sube()
decir mio.eco([1, 2.5, "ñ🎉", nulo, { a: [verdadero] }])
decir mio.eco(json.parse('''{"__proto__": {"x": 1}, "constructor": 2}'''))
bucle x en mio.pares() { decir x }
decir g.Array.from([1, 2, 3]).map(\x => x * 10)
decir g.Date.nuevo(0)
decir g.Math.max(1, 2.5) + g.Math.PI - g.Math.PI
decir externo.valor(g.Map([["a", 1]]))
decir g.Buffer.from("hola").toString("base64")
decir g.Buffer.from([1, 255])
decir mio.sucio()
decir error(\() => mio.falla())
decir error(\() => mio.enorme)
decir error(\() => mio.eco(9007199254740993))
decir error(\() => mio.nada())
decir error(\() => externo.modulo("js", "no-existe-esta"))
"#,
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[..18],
        [
            "cargado",
            "hola Ana!",
            "8",
            "soy Ana",
            "42",
            "2",
            "[1, 2.5, ñ🎉, nulo, { a: [true] }]",
            "{ __proto__: { x: 1 }, constructor: 2 }",
            "1",
            "{ a: 2 }",
            "[10, 20, 30]",
            "1970-01-01T00:00:00.000Z",
            "2.5",
            "{ a: 1 }",
            "aG9sYQ==",
            "<bytes 2: 01 ff>",
            "por debajo",
            "1",
        ]
    );
    assert!(lines[18].starts_with("JavaScript: RangeError: uy (") && lines[18].ends_with("mio.js, línea 6)"), "{}", lines[18]);
    assert!(lines[19].contains("1180591620717411303424 no cabe"), "{}", lines[19]);
    assert!(lines[20].contains("9007199254740993 no cabe exacto"), "{}", lines[20]);
    assert_eq!(lines[21], "El objeto de JavaScript no tiene 'nada'");
    assert!(lines[22].contains("npm install no-existe-esta"), "{}", lines[22]);
}

#[test]
fn each_file_has_its_own_libraries() {
    if python().is_none() {
        return;
    }
    let sb = Sandbox::new();
    sb.write("uno.urx", "usar python \"math\" como m\naccion raiz(x: float) => m.sqrt(x)\n");
    sb.write("dos.urx", "usar python \"math\" como m\naccion mayor() => m.floor(2.5)\n");
    let out = sb.run("usar \"uno\"\nusar \"dos\" como d\nusar python \"operator\" como m\ndecir [raiz(4.0), d.mayor(), m.add(1, 2)]\n");
    assert_eq!(out, "[2, 2, 3]\n");
    let e = sb.run_err("usar \"uno\"\ndecir m.pi\n");
    assert!(e.contains("Identificador no definido 'm'"), "{e}");
    let e = sb.run_err("usar \"dos\" como d\ndecir d.m\n");
    assert!(e.contains("El módulo 'd' no tiene 'm'"), "{e}");
}

#[test]
fn the_compilers_agree_on_what_comes_from_other_languages() {
    let sb = Sandbox::new();
    let compiler = repo().join("compiler/main.urx");
    let compiler = compiler.to_str().unwrap();
    sb.write("m.urx", "usar python \"math\"\naccion raiz(x: float) => math.sqrt(x)\n");
    sb.write(
        "main.urx",
        "usar \"m\"\nusar js \"a/b\" como ab\nexterno \"libm\" {\n    accion coseno(x: float) -> float = \"cos\"\n    \
         accion llenar(v: [uint8], p: puntero, t: text?) -> text?; accion sin(x: float32)\n}\n\
         fijo externo = 1\ndecir intentar(\\() => coseno(1.0)).error\ndecir externo + ab.x\ndecir raiz(1.0)\n",
    );
    let warning = sb.umbrix(&["build", "--node", "main.urx", "-o", "rust.js"]);
    let warning = lines(&warning.stdout) + &lines(&warning.stderr);
    for name in ["usar python \"math\"", "usar js \"a/b\"", "externo \"libm\""] {
        assert!(warning.contains(name), "{warning}");
    }
    ok(sb.umbrix(&["run", compiler, "main.urx", "-o", "suyo.js"]));
    assert!(sb.read("rust.js") == sb.read("suyo.js"));
    if has("node") {
        let out = sb.command("node").arg("rust.js").output().unwrap();
        assert!(lines(&out.stderr).contains("'usar python \"math\"' no está disponible en Node"));
    }
    for code in [
        "usar python \"os.path\"",
        "usar python \"x\" como si",
        "usar python \"a\" \"b\"",
        "usar rust",
        "externo \"m\" { accion f(x: double) -> long }",
        "externo \"m\" { accion f(a: int, a: int) }",
        "externo \"m\" { accion f(a) }",
        "externo \"m\" { accion f() -> [int] }",
        "externo \"m\" { f() }",
        "externo \"m\" { accion f() = 3 }",
        "externo \"m\" { accion f(b: [text]) }",
        "externo \"m\" { accion f(b: cosa",
        "si verdadero { externo \"m\" { accion f() } }",
        "usar \"m\" como np\nusar python \"numpy\" como np",
        "usar \"m\" como u\nu.math",
    ] {
        sb.write("mal.urx", code);
        let expected = err(sb.umbrix(&["build", "--node", "mal.urx"]));
        let out = sb.umbrix(&["run", compiler, "mal.urx"]);
        assert_eq!(lines(&out.stdout), expected, "{code}");
    }
}

#[test]
fn functions_of_c_libraries() {
    let sb = Sandbox::new();
    let out = sb.run(
        "externo \"libm\" {\n    accion coseno(x: float) -> float = \"cos\"\n    accion pow(x: float, y: float) -> float\n}\n\
         externo \"libc\" {\n    accion valor(n: int) -> int = \"abs\"\n    accion largo(s: text) -> uint64 = \"strlen\"\n    \
         accion copiar(a: [uint8], s: text, n: uint64) -> puntero = \"memcpy\"\n    accion variable(s: text) -> text? = \"getenv\"\n}\n\
         decir coseno(0.0) + pow(2.0, 10.0)\ndecir [valor(-7), largo(\"ñandú\")]\n\
         fijo lugar = bytes.nuevo(8)\ncopiar(lugar, \"hola\", 4)\ndecir externo.texto(lugar)\n\
         decir variable(\"NO_HAY_NADA\") ?? \"nada\"\ndecir intentar(\\() => valor(4294967296)).error\n",
    );
    assert_eq!(
        out,
        "1025\n[7, 7]\nhola\nnada\nArgumento 1 de la función de C 'abs': 4294967296 no cabe en un 'int' de C\n"
    );
    // The types are the ones declared.
    let e = sb.run_err("externo \"libm\" { accion cos(x: float) -> float }\ncos(\"a\")\n");
    assert!(e.contains("'float'"), "{e}");
    let e = sb.run_err("externo \"no_hay_tal_cosa\" { accion f() }\nf()\n");
    assert!(e.contains("No se encontró la biblioteca de C 'no_hay_tal_cosa'"), "{e}");
}

#[test]
fn every_type_of_c_goes_and_comes_back() {
    let compiler = ["gcc", "clang", "cc"].into_iter().find(|c| has(c));
    let Some(compiler) = compiler.filter(|_| cfg!(unix)) else {
        return;
    };
    let sb = Sandbox::new();
    sb.write(
        "mia.c",
        "#include <stdint.h>\n#include <stdbool.h>\n#include <string.h>\n\
         double mezcla(int a, double b, int64_t c, float d, uint8_t e, const char *s) { return a + b*10 + c*100 + d*1000 + e*10000 + strlen(s)*100000.0; }\n\
         bool par(int n) { return n % 2 == 0; }\n\
         void doblar(double *v, int n) { for (int i = 0; i < n; i++) v[i] *= 2; }\n\
         void mitades(float *v, int16_t *w, int n) { for (int i = 0; i < n; i++) { v[i] /= 2; w[i] = -w[i]; } }\n\
         float mitad(float x) { return x / 2; }\n\
         int8_t menos(void) { return -1; }\nuint64_t enorme(void) { return UINT64_MAX; }\n\
         int seis(int a, int b, int c, int d, int e, int f) { return a + 2*b + 3*c + 4*d + 5*e + 6*f; }\n\
         double ocho(double a, double b, double c, double d, double e, double f, double g, double h) { return a+2*b+3*c+4*d+5*e+6*f+7*g+8*h; }\n\
         const char *nombre(int n) { return n ? \"Ana\" : 0; }\n\
         int muere(int64_t donde) { return *(volatile int *)donde; }\n",
    );
    let end = if cfg!(target_os = "macos") { "dylib" } else { "so" };
    let made = sb.command(compiler).args(["-shared", "-fPIC", "-o", &format!("lib con espacio.{end}"), "mia.c"]).status();
    assert!(made.unwrap().success());
    const DECLARED: &str = "externo \"./lib con espacio\" {\n\
        accion mezcla(a: int, b: float, c: int64, d: float32, e: uint8, s: text) -> float\n\
        accion par(n: int) -> bool\naccion doblar(v: [float], n: int)\n\
        accion mitades(v: [float32], w: [int16], n: int)\naccion mitad(x: float32) -> float32\n\
        accion menos() -> int8\naccion enorme() -> uint64\n\
        accion seis(a: int, b: int, c: int, d: int, e: int, f: int) -> int\n\
        accion ocho(a: float, b: float, c: float, d: float, e: float, f: float, g: float, h: float) -> float\n\
        accion nombre(n: int) -> text?\naccion siempre(n: int) -> text = \"nombre\"\naccion muere(n: int64) -> int\n}\n";
    let out = sb.run(&format!(
        "{DECLARED}{}",
        "decir mezcla(1, 2.0, 3, 4.0, 5, \"abc\")\ndecir [par(3), par(4)]\nfijo v = [1.0, 2.5]\ndoblar(v, 2)\n\
         fijo w = [1, -2]\nmitades(v, w, 2)\ndecir [v, w]\ndecir [mitad(3.0), menos(), seis(1, 2, 3, 4, 5, 6)]\n\
         decir ocho(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0)\ndecir intentar(\\() => enorme()).error\n\
         decir [nombre(1), nombre(0)]\ndecir intentar(\\() => siempre(0)).error\n"
    ));
    assert_eq!(
        out,
        "354321\n[false, true]\n[[1, 2.5], [-1, 2]]\n[1.5, -1, 91]\n204\n\
         18446744073709551615 no cabe en un 'int' de Umbrix\n[Ana, nulo]\n\
         La función de C 'nombre' no dio un texto (NULL). Si puede pasar, declárala con '-> text?'\n"
    );
    // A wrong declaration ends the program, but it says which one it was.
    sb.write("main.urx", &format!("{DECLARED}muere(8)\n"));
    let out = sb.umbrix(&["run", "main.urx"]);
    assert!(!out.status.success());
    let said = lines(&out.stderr);
    assert!(said.contains("La función de C 'muere' de './lib con espacio' usó memoria que no es suya"), "{said}");
}

#[test]
fn libraries_of_python_are_part_of_the_project() {
    let Some(python) = python() else { return };
    let sb = Sandbox::new();
    let has_pip = sb.command(python).args(["-m", "pip", "--version"]).output();
    if !has_pip.is_ok_and(|o| o.status.success()) {
        return;
    }
    // A package made here stands for the ones of the internet.
    sb.write(
        "crear.py",
        "import zipfile\nfor v in ['1.0', '1.2']:\n    z = zipfile.ZipFile('rueda/mi_saludo-%s-py3-none-any.whl' % v, 'w')\n    \
         d = 'mi_saludo-%s.dist-info/' % v\n    z.writestr('mi_saludo.py', 'def hola(): return \"hola %s\"' % v)\n    \
         z.writestr(d + 'METADATA', 'Metadata-Version: 2.1\\nName: mi-saludo\\nVersion: %s\\n' % v)\n    \
         z.writestr(d + 'WHEEL', 'Wheel-Version: 1.0\\nGenerator: x\\nRoot-Is-Purelib: true\\nTag: py3-none-any\\n')\n    \
         z.writestr(d + 'RECORD', 'mi_saludo.py,,\\n' + d + 'METADATA,,\\n' + d + 'WHEEL,,\\n' + d + 'RECORD,,\\n')\n    z.close()\n",
    );
    fs::create_dir_all(sb.path("rueda")).unwrap();
    assert!(sb.command(python).arg("crear.py").status().unwrap().success());
    let umbrix = |args: &[&str]| {
        let mut cmd = sb.command(env!("CARGO_BIN_EXE_umbrix"));
        cmd.args(args).env("PIP_NO_INDEX", "1").env("PIP_FIND_LINKS", sb.path("rueda")).env_remove("PIP_INDEX_URL");
        cmd.output().unwrap()
    };
    let out = ok(umbrix(&["add", "python:mi-saludo"]));
    assert!(out.contains("Biblioteca 'mi-saludo' de Python agregada"), "{out}");
    assert!(sb.read("umbrix.toml").contains("[python]\nmi-saludo = \"1.2\"\n"), "{}", sb.read("umbrix.toml"));
    let program = "usar python \"mi_saludo\" como s\ndecir s.hola()\n";
    assert_eq!(sb.run(program), "hola 1.2\n");
    ok(umbrix(&["add", "python:mi-saludo@1.0"]));
    assert_eq!(sb.run(program), "hola 1.0\n");
    // Nothing to do the second time.
    assert!(!ok(umbrix(&["install"])).contains("Instalando"));
    let e = err(umbrix(&["add", "python:no-hay-tal"]));
    assert!(e.contains("pip no pudo instalar"), "{e}");
    assert!(!sb.read("umbrix.toml").contains("no-hay-tal"));
    assert!(err(umbrix(&["add", "python:--index-url=x"])).contains("no es una biblioteca de Python"));
}
