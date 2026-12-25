use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use umbrix_eval::Interpreter;
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;
use umbrix_typecheck::TypeChecker;

/// Executes Umbrix (.urx) source code from C / C++ / Go / Python (ctypes) / C# (P/Invoke).
/// Returns a heap-allocated UTF-8 C string with the captured output (or error message).
/// Caller MUST free the returned pointer with `umbrix_free_string`.
#[no_mangle]
pub extern "C" fn umbrix_eval_c(source: *const c_char) -> *mut c_char {
    if source.is_null() {
        return to_c_string("Error: puntero nulo");
    }

    let c_str = unsafe { CStr::from_ptr(source) };
    let Ok(code) = c_str.to_str() else {
        return to_c_string("Error: código fuente no es UTF-8 válido");
    };

    let result = eval_to_string(code);
    to_c_string(&result)
}

/// Frees a string previously returned by `umbrix_eval_c`.
#[no_mangle]
pub extern "C" fn umbrix_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

pub fn eval_to_string(code: &str) -> String {
    let tokens = match Lexer::tokenize(code) {
        Ok(t) => t,
        Err(errs) => {
            return errs
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        }
    };
    let program = match Parser::parse(tokens) {
        Ok(p) => p,
        Err(errs) => {
            return errs
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        }
    };
    if let Err(errs) = TypeChecker::check_program(&program) {
        return errs
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n");
    }

    let mut interp = Interpreter::with_captured_output();
    match interp.eval_program(&program) {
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
}
