/* Demo real: llamar a Umbrix desde C / C++ usando umbrix.h y umbrix_ffi.dll
 * Compilar (MinGW / MSVC):
 *   gcc bridges/c_demo.c -Icrates/umbrix-ffi/include -Ltarget/release -lumbrix_ffi -o c_demo.exe
 */
#include <stdio.h>
#include "umbrix.h"

int main(void) {
    const char* urx =
        "def x = 21\n"
        "say \"Hola desde C llamando a Umbrix! 21 * 2 = {x * 2}\"\n";

    char* output = umbrix_eval_c(urx);
    printf("%s\n", output);
    umbrix_free_string(output);
    return 0;
}
