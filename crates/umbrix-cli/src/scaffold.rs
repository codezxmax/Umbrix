//! `umbrix new`: small projects that already work, to start from.

use std::fs;
use std::path::Path;

struct Template {
    name: &'static str,
    /// What the person can do first.
    first_step: &'static str,
    files: &'static [(&'static str, &'static str)],
    /// The `[permisos]` table: what the program needs, and nothing else.
    permissions: &'static str,
}

macro_rules! template {
    ($name:literal, $first:literal, $($file:literal),*) => {
        Template {
            name: $name,
            first_step: $first,
            files: &[$(($file, include_str!(concat!("../plantillas/", $name, "/", $file)))),*],
            permissions: "",
        }
    };
}

const WEB_PERMISSIONS: &str = "\n\
    # Lo único que el programa puede tocar fuera de sí mismo. Agrega aquí lo que necesite.\n\
    [permisos]\n\
    leer = [\"visitas.json\"]\n\
    escribir = [\"visitas.json\"]\n\
    servir = [8080]\n";

const API_PERMISSIONS: &str = "\n\
    # Lo único que el programa puede tocar fuera de sí mismo. Agrega aquí lo que necesite.\n\
    [permisos]\n\
    leer = [\"notas.json\"]\n\
    escribir = [\"notas.json\"]\n\
    entorno = [\"PUERTO\"]\n\
    servir = true\n";

/// The first one is the default.
const TEMPLATES: &[Template] = &[
    template!(
        "consola",
        "umbrix run src/main.urx agregar Aprender Umbrix",
        "README.md",
        "src/main.urx",
        "src/tareas.urx",
        "tests/tareas_test.urx"
    ),
    Template {
        permissions: WEB_PERMISSIONS,
        ..template!(
            "web",
            "umbrix run src/main.urx",
            "README.md",
            "src/main.urx",
            "src/sitio.urx",
            "tests/sitio_test.urx"
        )
    },
    Template {
        permissions: API_PERMISSIONS,
        ..template!(
            "api",
            "umbrix run src/main.urx",
            "README.md",
            "src/main.urx",
            "src/api.urx",
            "src/notas.urx",
            "tests/api_test.urx"
        )
    },
    template!(
        "juego",
        "umbrix run src/main.urx",
        "README.md",
        "src/main.urx",
        "src/juego.urx",
        "tests/juego_test.urx"
    ),
];

fn names() -> String {
    let names: Vec<&str> = TEMPLATES.iter().map(|t| t.name).collect();
    names.join("|")
}

/// `umbrix new <proyecto> [--plantilla consola|web|api|juego]`. Returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let mut project = None;
    let mut template = TEMPLATES[0].name;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--plantilla" | "--template" => match args.next() {
                Some(name) => template = name,
                None => {
                    eprintln!("Escribe la plantilla: --plantilla {}", names());
                    return 1;
                }
            },
            other if project.is_none() && !other.starts_with('-') => project = Some(other),
            other => {
                eprintln!("No se entiende '{}'", other);
                return 1;
            }
        }
    }
    let Some(project) = project else {
        eprintln!("Uso: umbrix new <nombre_proyecto> [--plantilla {}]", names());
        return 1;
    };
    match create_project(project, template) {
        Ok(template) => {
            println!("Proyecto Umbrix '{}' creado (con umbrix.toml y src/main.urx).", project);
            println!();
            println!("Para empezar:");
            println!("  cd {}", if project.contains(' ') { format!("\"{}\"", project) } else { project.into() });
            println!("  {}", template.first_step);
            println!("  umbrix test");
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn create_project(place: &str, template: &str) -> Result<&'static Template, String> {
    let template = TEMPLATES
        .iter()
        .find(|t| t.name == template)
        .ok_or_else(|| format!("No existe la plantilla '{}'. Hay: {}", template, names()))?;
    let root = Path::new(place);
    let name = root.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    // It ends up inside programs and commands.
    let is_good = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.');
    if name.trim().is_empty() || !name.chars().all(is_good) {
        return Err(format!(
            "'{}' no sirve como nombre: usa letras, números, espacios, '-' y '_'",
            place
        ));
    }
    if root.exists() {
        return Err(format!("La carpeta '{}' ya existe.", place));
    }

    let manifest = format!(
        "[project]\nname = \"{}\"\nversion = \"0.1.0\"\nentry = \"src/main.urx\"\numbrix = \"{}\"\n",
        name,
        env!("CARGO_PKG_VERSION")
    ) + template.permissions;
    let ignored = "/.umbrix_modules\n";
    // What an assistant reads before it touches the project.
    let guide = crate::guide::for_project(name);
    let own = [
        ("umbrix.toml", manifest.as_str()),
        (".gitignore", ignored),
        ("AGENTS.md", guide.as_str()),
    ];
    for (file, text) in own.iter().chain(template.files) {
        let path = root.join(file);
        let folder = path.parent().unwrap_or(root);
        fs::create_dir_all(folder)
            .map_err(|e| format!("No se pudo crear '{}': {}", folder.display(), e))?;
        fs::write(&path, text.replace("{{nombre}}", name))
            .map_err(|e| format!("No se pudo crear '{}': {}", path.display(), e))?;
    }
    Ok(template)
}
