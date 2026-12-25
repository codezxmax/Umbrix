"""Demo real: llamar al motor Umbrix (.urx) desde Python usando umbrix_ffi.dll (ctypes)."""
import ctypes
import os
import sys

dll_path = os.path.abspath(
    os.path.join(os.path.dirname(__file__), "..", "target", "release", "umbrix_ffi.dll")
)

if not os.path.exists(dll_path):
    print(f"Primero compila la DLL con: cargo build --release -p umbrix-ffi\nBuscado en: {dll_path}")
    sys.exit(1)

lib = ctypes.CDLL(dll_path)
lib.umbrix_eval_c.argtypes = [ctypes.c_char_p]
lib.umbrix_eval_c.restype = ctypes.c_void_p
lib.umbrix_free_string.argtypes = [ctypes.c_void_p]
lib.umbrix_free_string.restype = None

code = """
act doble(x: int) -> int => x * 2
def total = [1, 2, 3, 4, 5] |> map(doble) |> sum
say "Ejecutado desde Python via umbrix_ffi.dll => total = {total}"
"""

ptr = lib.umbrix_eval_c(code.encode("utf-8"))
result = ctypes.string_at(ptr).decode("utf-8")
lib.umbrix_free_string(ptr)

print(result)
