# {{nombre}}

Una lista de tareas para la consola, hecha con [Umbrix](https://github.com/codezxmax/Umbrix).

```bash
umbrix run src/main.urx agregar Comprar pan   # agrega una tarea
umbrix run src/main.urx hecha 1               # la marca como hecha
umbrix run src/main.urx                       # muestra la lista
umbrix test                                   # ejecuta las pruebas
umbrix build src/main.urx -o {{nombre}}       # crea un ejecutable
```

- `src/main.urx`: lee las órdenes y muestra el resultado.
- `src/tareas.urx`: las tareas, sin nada de pantalla.
- `tests/`: las pruebas.
