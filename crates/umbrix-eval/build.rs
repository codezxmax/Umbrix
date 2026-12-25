//! Embeds the standard library and the JavaScript runtime, so `umbrix` is a single file
//! that always carries the versions it was built with.

use std::path::Path;
use std::{env, fs};

fn main() {
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../std");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("std folder")
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".urx"))
        .collect();
    names.sort();
    let entries: String = names
        .iter()
        .map(|n| {
            let path = dir.join(n).canonicalize().unwrap();
            format!("    ({:?}, include_str!({:?})),\n", format!("std/{n}"), path)
        })
        .collect();
    let js = Path::new("../umbrix-web/src");
    let runtime: String = ["node.js", "runtime.js"]
        .iter()
        .map(|n| {
            let path = js.join(n).canonicalize().unwrap();
            println!("cargo:rerun-if-changed={}", path.display());
            format!("    ({:?}, include_str!({:?})),\n", format!("js/{n}"), path)
        })
        .collect();
    // The codes of the errors, which the compiler written in Umbrix also shows.
    let codes = Path::new("../umbrix-ast/src/codigos.txt").canonicalize().unwrap();
    println!("cargo:rerun-if-changed={}", codes.display());
    let runtime = format!("{runtime}    (\"codigos.txt\", include_str!({codes:?})),\n");
    let code = format!(
        "pub const STD: &[(&str, &str)] = &[\n{entries}];\n\
         const JS: &[(&str, &str)] = &[\n{runtime}];\n"
    );
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("embedded_std.rs");
    fs::write(out, code).unwrap();
}
