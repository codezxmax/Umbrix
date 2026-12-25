# {{nombre}}

Adivina la palabra antes de quedarte sin vidas. Hecho con [Umbrix](https://github.com/codezxmax/Umbrix).

```bash
umbrix run src/main.urx                   # a jugar
umbrix test                               # ejecuta las pruebas
umbrix build src/main.urx -o {{nombre}}   # crea un ejecutable para compartir
```

- `src/main.urx`: la pantalla y el teclado. Aquí está la lista de palabras.
- `src/juego.urx`: las reglas.
- `tests/`: las pruebas de las reglas.
