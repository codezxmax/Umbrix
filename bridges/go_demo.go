// Demo real: llamar a Umbrix desde Go usando cgo y umbrix.h / umbrix_ffi.dll
package main

/*
#cgo CFLAGS: -I../crates/umbrix-ffi/include
#cgo LDFLAGS: -L../target/release -lumbrix_ffi
#include <stdlib.h>
#include "umbrix.h"
*/
import "C"
import (
	"fmt"
	"unsafe"
)

func main() {
	src := C.CString(`def msg = "Umbrix + Go"; say "Hola desde {msg}!"`)
	defer C.free(unsafe.Pointer(src))

	res := C.umbrix_eval_c(src)
	defer C.umbrix_free_string(res)

	fmt.Println(C.GoString(res))
}
