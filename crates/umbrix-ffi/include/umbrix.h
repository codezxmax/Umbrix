#ifndef UMBRIX_FFI_H
#define UMBRIX_FFI_H

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Evaluates Umbrix (.urx) source code and returns a newly allocated UTF-8 string
 * containing the program output (or error diagnostic).
 * Free the returned pointer with umbrix_free_string().
 *
 * Compatible with: C, C++, Go (cgo), Python (ctypes/cffi), C# (DllImport/PInvoke).
 */
char* umbrix_eval_c(const char* source);

/* Frees a string returned by umbrix_eval_c(). */
void umbrix_free_string(char* ptr);

#ifdef __cplusplus
}
#endif

#endif /* UMBRIX_FFI_H */
