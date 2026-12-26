# Umbrix para VS Code

Soporte oficial para **Umbrix** (`.urx`), el lenguaje de programación en español.

- Errores mientras escribes, con arreglos de un clic: «¿Quisiste decir…?», importar el módulo que falta, permitir cambios en una variable.
- Autocompletado de lo que hay en tu programa: variables, acciones con sus parámetros, campos después de un punto, módulos `std` (agrega el `usar` por ti) y plantillas.
- Explicación de cada nombre, palabra y función al pasar el ratón, y ayuda con los parámetros al llamar.
- Ir a la definición, buscar usos y cambiar un nombre en todo el proyecto. El cambio se comprueba antes de hacerlo.
- Esquema del archivo, formato y colores para la sintaxis en español y en su forma corta.
- Depurador: puntos de pausa con condiciones y mensajes, variables, pila de llamadas y expresiones. Pulsa F5 en un programa.
- Botón ▶ para ejecutar, y comandos para probar, compilar y formatear.

Necesita tener `umbrix` instalado: <https://github.com/codezxmax/Umbrix>. Con una versión anterior a la que incluye `umbrix lsp` funcionan los colores, el autocompletado básico y los errores al guardar.

## Opciones

- `umbrix.ruta`: ruta del programa `umbrix`, si no está en el PATH. Es una opción de tu equipo: un proyecto no puede cambiarla.

Si algo deja de responder, usa **Umbrix: Reiniciar ayuda del editor** en la paleta de comandos.
