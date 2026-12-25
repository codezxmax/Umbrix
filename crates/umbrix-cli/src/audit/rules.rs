//! What the audit looks for: each danger with its code, why it matters and how to fix it.
//! The codes never change: people write them in their programs and in their tools.

use super::value::{self, Safe, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Someone else can use it now: the command ends with an error.
    Serious,
    Notice,
}

/// A place where data of others does harm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Danger {
    Sql,
    Html,
    Code,
    Shell,
    Program,
    Path,
    Redirect,
    Fetch,
    Pattern,
    Header,
    Option,
    Password,
}

pub struct Rule {
    pub code: &'static str,
    pub title: &'static str,
    pub why: &'static str,
    pub fix: &'static str,
}

impl Danger {
    /// What makes a value harmless here.
    pub fn needs(self) -> Safe {
        match self {
            Self::Sql => value::SQL,
            Self::Html => value::HTML,
            Self::Code => value::CODE,
            Self::Shell | Self::Program => value::SHELL,
            Self::Path => value::PATH,
            Self::Redirect => value::GO,
            Self::Fetch => value::FETCH,
            Self::Pattern => value::PATTERN,
            Self::Header => value::HEADER,
            Self::Option => value::OPTION,
            Self::Password => value::KEPT,
        }
    }

    /// How serious it is with data from there. Few false alarms are worth more than many
    /// findings: what is normal in a program of the console says nothing.
    pub fn level(self, source: Source) -> Option<Level> {
        use Level::*;
        match (source, self) {
            (Source::Visitor, Self::Redirect | Self::Fetch | Self::Pattern | Self::Header | Self::Option) => {
                Some(Notice)
            }
            (Source::Visitor, _) => Some(Serious),
            (Source::Internet, Self::Sql | Self::Html | Self::Code | Self::Shell | Self::Program) => {
                Some(Serious)
            }
            (Source::Internet, Self::Path) => Some(Notice),
            (Source::Saved, Self::Html | Self::Sql | Self::Code | Self::Shell) => Some(Notice),
            (Source::Local, Self::Sql | Self::Code | Self::Shell) => Some(Notice),
            _ => None,
        }
    }

    pub fn rule(self) -> Rule {
        let rule = |code, title, why, fix| Rule { code, title, why, fix };
        match self {
            Self::Sql => rule(
                "SEG-SQL",
                "Un dato llega al texto de una consulta SQL",
                "Quien escriba algo como  ' OR 1=1 --  cambia la consulta: puede ver, modificar o borrar toda la base.",
                "Usa la etiqueta sql de std/sql, que envía el dato aparte: sql\"SELECT * FROM notas WHERE autor = {autor}\". Para el nombre de una columna: {sql_nombre(columna, [\"titulo\", \"fecha\"])}",
            ),
            Self::Html => rule(
                "SEG-HTML",
                "Un dato llega a una página sin escaparse",
                "Quien escriba un <script> lo ejecuta en el navegador de los demás, con la sesión de cada uno.",
                "Escribe la página con la etiqueta html de std/html, que escapa cada dato según su lugar: html\"<p>{comentario}</p>\"",
            ),
            Self::Code => rule(
                "SEG-CODIGO",
                "Un dato llega al código de otro lenguaje",
                "Quien lo escriba ejecuta lo que quiera en este equipo.",
                "Pásalo como dato: en Python con py_valor(dato), de std/interop; o usa os.run(\"programa\", [dato])",
            ),
            Self::Shell => rule(
                "SEG-ORDEN",
                "Un dato llega a una orden de la terminal",
                "Quien escriba  ; rm -rf ~  ejecuta otra orden en este equipo.",
                "Usa la etiqueta comando de std/comando, que no pasa por la terminal: comando\"git log -- {archivo}\".ejecutar()",
            ),
            Self::Program => rule(
                "SEG-PROGRAMA",
                "Un dato decide qué programa se ejecuta",
                "Quien lo escriba elige cualquier programa de este equipo.",
                "Escribe el nombre del programa en el código. Si hay varios, elige con segun: segun formato { \"pdf\" => \"pdftotext\", _ => fallar(\"No se admite\") }",
            ),
            Self::Path => rule(
                "SEG-RUTA",
                "Un dato decide qué archivo se usa",
                "Con  ../../  se llega a cualquier archivo de este equipo.",
                "Revísala con ruta_segura(carpeta, dato), de std/web, que da nulo si intenta salir de la carpeta. Para entregar archivos: carpeta_publica(\"publico\")",
            ),
            Self::Redirect => rule(
                "SEG-DESTINO",
                "Un dato decide a qué página se manda a la persona",
                "Un enlace que parece de tu sitio puede terminar en una copia falsa que pide la clave.",
                "Usa redirigir(destino_local(destino)), de std/web, que solo acepta páginas de tu sitio",
            ),
            Self::Fetch => rule(
                "SEG-URL",
                "Un dato decide a qué dirección se conecta el servidor",
                "El servidor alcanza lugares que la persona no, como otros programas de este equipo o de tu red.",
                "Escribe el sitio en el código y agrega solo la parte que cambia, o ejecuta el programa con --aislado --permitir=red:el-sitio.com",
            ),
            Self::Pattern => rule(
                "SEG-PATRON",
                "Un dato se usa como patrón de una expresión regular",
                "Sus signos cambian qué coincide, y uno mal escrito detiene la acción.",
                "Para buscar un texto tal cual usa contains(texto, dato) o posicion(texto, dato)",
            ),
            Self::Header => rule(
                "SEG-CABECERA",
                "Un dato decide el nombre de una cabecera",
                "Puede cambiar lo que el navegador permite hacer con la respuesta.",
                "Escribe el nombre de la cabecera en el código; el dato solo puede ir en su valor",
            ),
            Self::Option => rule(
                "SEG-OPCION",
                "Un dato puede volverse una opción del programa que se ejecuta",
                "Si empieza con '-' el programa lo toma como una opción, y algunas escriben archivos o ejecutan otras cosas.",
                "Escribe \"--\" antes de los datos: os.run(\"git\", [\"log\", \"--\", archivo]), o usa la etiqueta comando de std/comando, que lo revisa",
            ),
            Self::Password => rule(
                "SEG-CLAVE",
                "Una clave se guarda sin protegerla",
                "Quien consiga el archivo tiene las claves de todos, que suelen ser las mismas de su correo.",
                "Guarda auth_hash(clave), de std/auth, y compruébala con auth_verificar(clave, hash). crypto.sha256 no sirve: se prueban millones por segundo",
            ),
        }
    }
}

pub const SECRET: Rule = Rule {
    code: "SEG-SECRETO",
    title: "Hay un secreto escrito en el código",
    why: "Lo ve cualquiera que reciba el programa o su repositorio, también en versiones antiguas.",
    fix: "Léelo del entorno: os.env(\"MI_CLAVE\"). Si ya lo publicaste, cámbialo por uno nuevo donde te lo dieron",
};

pub const COOKIE: Rule = Rule {
    code: "SEG-COOKIE",
    title: "Una cookie puede viajar sin cifrar",
    why: "Sin 'segura', si alguien entra por http:// la cookie se puede leer en el camino y usar su sesión.",
    fix: "Agrega segura: verdadero cuando el sitio use https: con_cookie(respuesta, \"sesion\", token, segura: CON_HTTPS)",
};

pub const CORS: Rule = Rule {
    code: "SEG-CORS",
    title: "Cualquier página de internet puede usar este servidor",
    why: "Con cors: \"*\" una página ajena puede enviar peticiones desde el navegador de tus visitantes, y leer las respuestas.",
    fix: "Escribe solo los sitios que lo necesitan: { cors: [\"https://mi-sitio.com\"] }",
};

pub const FORGED: Rule = Rule {
    code: "SEG-CSRF",
    title: "Un formulario que cambia algo no lleva el código de su sesión",
    why: "El servidor ya rechaza los formularios que los navegadores marcan como de otro sitio; el código protege también cuando esa marca falta.",
    fix: "Pon {csrf_html(token)} dentro del <form> y, al recibirlo, comprueba csrf_valido(req, token). Están en std/session",
};

pub const OPEN: Rule = Rule {
    code: "SEG-RED",
    title: "El servidor atiende a otros equipos",
    why: "Todos los que estén en la misma red pueden entrar, y lo que se envía viaja sin cifrar.",
    fix: "Si es solo para este equipo quita 'direccion'. Si es para internet, déjalo en 127.0.0.1 detrás de un proxy con https y usa { proxy: verdadero }",
};

pub const PACKAGE: Rule = Rule {
    code: "SEG-PAQUETE",
    title: "Un paquete no tiene su versión fija",
    why: "En otro equipo se puede descargar otro código distinto del que probaste.",
    fix: "Ejecuta 'umbrix install' y guarda umbrix.lock junto con tu proyecto",
};

/// Every code, for the ones that are accepted in a comment.
pub fn codes() -> Vec<&'static str> {
    use Danger::*;
    let dangers = [Sql, Html, Code, Shell, Program, Path, Redirect, Fetch, Pattern, Header, Option, Password];
    let others = [SECRET, COOKIE, CORS, FORGED, OPEN, PACKAGE].map(|r| r.code);
    dangers.iter().map(|d| d.rule().code).chain(others).collect()
}
