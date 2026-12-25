use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use umbrix_eval::modules::Project;
use umbrix_eval::Interpreter;
use umbrix_typecheck::TypeChecker;

/// Executes Umbrix (.urx) source code from C / C++ / Go / Python (ctypes) / C# (P/Invoke).
/// Returns a heap-allocated UTF-8 C string with the captured output (or error message).
/// Caller MUST free the returned pointer with `umbrix_free_string`.
///
/// # Safety
/// `source` must be null or point to a NUL-terminated string that stays valid during the call.
#[no_mangle]
pub unsafe extern "C" fn umbrix_eval_c(source: *const c_char) -> *mut c_char {
    if source.is_null() {
        return to_c_string("Error: puntero nulo");
    }

    let c_str = unsafe { CStr::from_ptr(source) };
    let Ok(code) = c_str.to_str() else {
        return to_c_string("Error: código fuente no es UTF-8 válido");
    };

    // A panic must not unwind into the caller, which may not be Rust.
    let result = catch_unwind(AssertUnwindSafe(|| eval_to_string(code)))
        .unwrap_or_else(|_| "Error interno de Umbrix".to_string());
    to_c_string(&result)
}

/// Frees a string previously returned by `umbrix_eval_c`.
///
/// # Safety
/// `ptr` must be null or a pointer returned by `umbrix_eval_c` that was not freed yet.
#[no_mangle]
pub unsafe extern "C" fn umbrix_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

pub fn eval_to_string(code: &str) -> String {
    // The host may call us from a thread with a small stack.
    umbrix_eval::with_large_stack(|| eval(code))
}

fn eval(code: &str) -> String {
    let join = |errs: &[umbrix_ast::Diagnostic]| {
        errs.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let project = match Project::load("<ffi>", code, Path::new(".")) {
        Ok(p) => p,
        Err(e) => return join(&e.errors),
    };
    let modules: Vec<_> = project
        .modules
        .iter()
        .map(|m| (&m.program, !m.is_std))
        .collect();
    if let Err(errs) = TypeChecker::check_project(&project.main, &modules, false) {
        return join(&errs);
    }

    let mut interp = Interpreter::with_captured_output();
    match interp.eval_program(&project.main) {
        Ok(val) => {
            let out = interp.take_output();
            if out.is_empty() {
                val.to_string()
            } else {
                out.join("\n")
            }
        }
        Err(e) => e.to_string(),
    }
}

fn to_c_string(s: &str) -> *mut c_char {
    CString::new(s.replace('\0', ""))
        .unwrap_or_else(|_| CString::new("").unwrap())
        .into_raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_evaluates_umbrix_code() {
        let out = eval_to_string(r#"def x = 21; say "{x * 2}""#);
        assert_eq!(out, "42");
    }

    #[test]
    fn ffi_reports_problems_without_taking_the_host_down() {
        assert!(eval_to_string("act f(n: int) -> int => f(n)\nf(1)").contains("Recursión"));
        assert!(eval_to_string("os.exit(7)").contains("código 7"));
        assert!(eval_to_string("use \"std/no_existe\"").contains("No se encontró"));
        let ptr = unsafe { umbrix_eval_c(std::ptr::null()) };
        unsafe { umbrix_free_string(ptr) };
    }
}
