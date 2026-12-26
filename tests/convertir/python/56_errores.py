class ErrorApp(Exception):
    codigo = 500
    def __init__(self, mensaje, **datos):
        super().__init__(mensaje)
        self.mensaje = mensaje
        self.datos = datos
    def como_dict(self): return {"codigo": self.codigo, "mensaje": self.mensaje, **self.datos}
class NoEncontrado(ErrorApp):
    codigo = 404
class Invalido(ErrorApp, ValueError):
    codigo = 422
    def __str__(self): return f"[{self.codigo}] {self.mensaje}"
def probar(f, *a):
    try:
        return f(*a)
    except NoEncontrado as e:
        return e.como_dict()
    except (KeyError, IndexError) as e:
        return f"{type(e).__name__}: {e}"
    except ValueError as e:
        return f"valor: {e}"
    except Exception as e:
        return f"otro {e.__class__.__name__} {e.args}"
    else:
        return "x"
    finally:
        print("fin")
def lanzar(tipo, *a, **k): raise tipo(*a, **k)
print(probar(lanzar, NoEncontrado, "no está"))
print(probar(lambda: lanzar(NoEncontrado, "b", id=3)))
print(probar(lanzar, Invalido, "mal"))
print(probar(lanzar, KeyError, "k"), probar(lambda: [][1]), probar(lambda: {}["z"]))
print(probar(lambda: 1 / 0), probar(lambda: int("x")))
mapa = {404: NoEncontrado, 422: Invalido}
for c in mapa:
    try: raise mapa[c]("m")
    except ErrorApp as e: print(c, e.codigo, str(e), repr(e.mensaje))
try:
    try: raise ValueError("a")
    except ValueError as e: raise RuntimeError("b") from e
except RuntimeError as e: print(e, "causa:", e.__cause__)
def g():
    try: return "a"
    finally: print("limpia")
print(g())
class Recurso:
    def __enter__(self): print("abre"); return self
    def __exit__(self, t, v, tb): print("cierra", t.__name__ if t else None, v); return t is ValueError
with Recurso() as r: print("dentro")
with Recurso(): raise ValueError("tragado")
try:
    with Recurso(): raise KeyError("sale")
except KeyError as e: print("afuera", e)
import traceback, sys
try: assert 1 == 2, "no son"
except AssertionError as e: print("assert", e)
