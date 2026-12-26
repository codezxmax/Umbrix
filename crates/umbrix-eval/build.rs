//! Embeds the standard library, the JavaScript runtime and the tools written in Umbrix, so
//! `umbrix` is a single file that always carries the versions it was built with.

use std::path::Path;
use std::{env, fs};

/// The programs of a folder of the repository, as the entries of a list.
fn programs_in(folder: &str) -> String {
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..").join(folder);
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("folder of the repository")
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".urx"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|n| {
            let path = dir.join(n).canonicalize().unwrap();
            format!("    ({:?}, include_str!({:?})),\n", format!("{folder}/{n}"), path)
        })
        .collect()
}

fn main() {
    let entries = programs_in("std");
    let tools = programs_in("compiler") + &programs_in("convertidor");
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
    // What a program converted to Python needs.
    let python = Path::new("../../convertidor/nucleo.py").canonicalize().unwrap();
    println!("cargo:rerun-if-changed={}", python.display());
    let runtime = format!(
        "{runtime}    (\"codigos.txt\", include_str!({codes:?})),\n    (\"py/nucleo.py\", include_str!({python:?})),\n"
    );
    let code = format!(
        "pub const STD: &[(&str, &str)] = &[\n{entries}];\n\
         const JS: &[(&str, &str)] = &[\n{runtime}];\n\
         const TOOLS: &[(&str, &str)] = &[\n{tools}];\n"
    );
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("embedded_std.rs");
    fs::write(out, code).unwrap();
}
