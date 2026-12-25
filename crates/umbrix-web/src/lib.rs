//! Compiler from Umbrix to a web page. The `umbrix` program uses it for `build --web`,
//! and the online editor runs this same crate inside the browser as WebAssembly.

mod webgen;

pub use webgen::{build_page, Page};

use std::path::Path;
use umbrix_ast::visit::prune_unused_acts;
use umbrix_ast::Diagnostic;
use umbrix_eval::modules::{Project, Sources};
use umbrix_eval::stdlib::to_json;
use umbrix_eval::{Value, ValueMap};
use umbrix_typecheck::TypeChecker;

/// Checks and compiles code that is not in a file. Only `std/` can be imported.
pub fn compile(code: &str, title: &str) -> Result<Page, String> {
    let show = |sources: &Sources, errs: &[Diagnostic]| -> String {
        errs.iter().map(|e| sources.format(e)).collect()
    };
    let project = Project::load("programa.urx", code, Path::new("."))
        .map_err(|e| show(&e.sources, &e.errors))?;
    let modules: Vec<_> = project
        .modules
        .iter()
        .map(|m| (&m.program, !m.is_std))
        .collect();
    TypeChecker::check_project(&project.main, &modules, false)
        .map_err(|errs| show(&project.sources, &errs))?;
    let program = project
        .flatten()
        .map_err(|e| show(&project.sources, &[e]))?;
    Ok(build_page(&prune_unused_acts(&program), title))
}

/// Same as `compile`, answering in JSON: `{ html, avisos }` or `{ error }`.
fn compile_to_json(code: &str) -> String {
    let texts = |items: Vec<String>| {
        let items = items.into_iter().map(Value::Text).collect();
        Value::List(std::rc::Rc::new(std::cell::RefCell::new(items)))
    };
    let answer = match compile(code, "Umbrix") {
        Ok(page) => ValueMap::from([
            ("html".to_string(), Value::Text(page.html)),
            ("avisos".to_string(), texts(page.unavailable)),
        ]),
        Err(message) => ValueMap::from([("error".to_string(), Value::Text(message))]),
    };
    let answer = Value::Map(std::rc::Rc::new(std::cell::RefCell::new(answer)));
    to_json(&answer, Default::default()).unwrap_or_default()
}

/// Reserves `len` bytes for the page to write the code in.
#[no_mangle]
pub extern "C" fn umbrix_alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Releases memory from `umbrix_alloc` or `umbrix_compile`.
///
/// # Safety
/// `ptr` and `len` must be exactly those of one block that was not released yet.
#[no_mangle]
pub unsafe extern "C" fn umbrix_free(ptr: *mut u8, len: usize) {
    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
}

/// Compiles the code at `ptr`. The answer is the size of a JSON text, as 4 little-endian
/// bytes, followed by the text itself.
///
/// # Safety
/// `ptr` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn umbrix_compile(ptr: *const u8, len: usize) -> *mut u8 {
    let code = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len));
    let json = compile_to_json(&code);
    let mut out = (json.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(json.as_bytes());
    Box::into_raw(out.into_boxed_slice()).cast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_with_a_page_or_an_error() {
        let ok = compile_to_json("usar \"std/math\"\ndecir factorial(5)");
        assert!(ok.contains("\"html\":\"<!DOCTYPE html>"), "{ok}");
        let bad = compile_to_json("decir nada_de_esto");
        assert!(bad.contains("Identificador no definido"), "{bad}");
        assert!(bad.contains("programa.urx:1:7"), "{bad}");
    }

    #[test]
    fn the_exported_functions_agree_on_memory() {
        let code = "decir \"ñ\"";
        unsafe {
            let input = umbrix_alloc(code.len());
            std::ptr::copy_nonoverlapping(code.as_ptr(), input, code.len());
            let out = umbrix_compile(input, code.len());
            umbrix_free(input, code.len());
            let mut size = [0u8; 4];
            std::ptr::copy_nonoverlapping(out, size.as_mut_ptr(), 4);
            let size = u32::from_le_bytes(size) as usize;
            let json = std::slice::from_raw_parts(out.add(4), size);
            assert!(std::str::from_utf8(json).unwrap().starts_with("{\"avisos\":[]"));
            umbrix_free(out, size + 4);
        }
    }
}
