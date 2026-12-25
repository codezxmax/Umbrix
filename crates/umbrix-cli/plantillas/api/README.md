# {{nombre}}

Una API de notas, hecha con [Umbrix](https://github.com/codezxmax/Umbrix).

```bash
umbrix run src/main.urx    # escucha en http://127.0.0.1:8080
umbrix test                # ejecuta las pruebas
```

| Petición | Qué hace |
|---|---|
| `GET /notas` | Todas las notas |
| `POST /notas` | Crea una: `{"titulo": "Comprar pan", "texto": "integral"}` |
| `GET /notas/1` | Una nota |
| `DELETE /notas/1` | La borra |

- `src/main.urx`: pone en marcha el servidor. El puerto se cambia con la variable `PUERTO`.
- `src/api.urx`: las rutas.
- `src/notas.urx`: las notas y cómo se guardan, en `notas.json`.
- `tests/`: las pruebas, que llaman a las rutas sin servidor.
