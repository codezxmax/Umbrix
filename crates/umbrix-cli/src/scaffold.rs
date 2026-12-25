use std::fs;
use std::path::Path;

pub fn create_project(name: &str) -> Result<(), String> {
    let root = Path::new(name);
    if root.exists() {
        return Err(format!("La carpeta '{}' ya existe.", name));
    }

    let proj_name = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name);

    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir)
        .map_err(|e| format!("No se pudo crear el directorio '{}': {}", name, e))?;

    let toml = format!(
        r#"[project]
name = "{name}"
version = "0.1.0"
entry = "src/main.urx"
umbrix = "{version}"
"#,
        name = proj_name,
        version = env!("CARGO_PKG_VERSION")
    );
    fs::write(root.join("umbrix.toml"), toml)
        .map_err(|e| format!("Error creando umbrix.toml: {}", e))?;

    let main_urx = format!(
        r#"# Proyecto {name} creado con Umbrix v{version}
act saludar(quien: text) -> text => "Hola {{quien}} desde {name}!"

"Mundo" |> saludar |> say
"#,
        name = proj_name,
        version = env!("CARGO_PKG_VERSION")
    );
    fs::write(src_dir.join("main.urx"), main_urx)
        .map_err(|e| format!("Error creando src/main.urx: {}", e))?;

    let readme = format!(
        r#"# {name}

Proyecto en **Umbrix (`.urx`)**.

```powershell
umbrix run src/main.urx
umbrix build src/main.urx -o {name}.exe
```
"#,
        name = proj_name
    );
    fs::write(root.join("README.md"), readme)
        .map_err(|e| format!("Error creando README.md: {}", e))?;

    fs::write(root.join(".gitignore"), "/.umbrix_modules\n")
        .map_err(|e| format!("Error creando .gitignore: {}", e))?;

    Ok(())
}
