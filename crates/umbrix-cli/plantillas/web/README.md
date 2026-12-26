# {{nombre}}

Un libro de visitas en la web, hecho con [Umbrix](https://github.com/codezxmax/Umbrix).

```bash
umbrix run src/main.urx    # y abre http://127.0.0.1:8080
umbrix dev src/main.urx    # se reinicia al guardar src/main.urx
umbrix test                # ejecuta las pruebas
```

- `src/main.urx`: pone en marcha el servidor.
- `src/sitio.urx`: las páginas y lo que hace cada ruta.
- `tests/`: las pruebas, que visitan las rutas sin abrir un navegador.

Las firmas se guardan en `visitas.json`.

El programa solo puede tocar lo que dice `[permisos]` en `umbrix.toml`: si más adelante necesita
otro archivo u otro sitio, agrégalo ahí. `umbrix auditar` revisa el código en busca de fallas de
seguridad.
