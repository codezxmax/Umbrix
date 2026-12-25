//! Embeds the standard library, so `umbrix` is a single file that always carries the
//! version of `std` it was built with.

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
    let code = format!("pub const STD: &[(&str, &str)] = &[\n{entries}];\n");
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("embedded_std.rs");
    fs::write(out, code).unwrap();
}
