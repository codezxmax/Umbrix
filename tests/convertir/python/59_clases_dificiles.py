import functools, re
class Registro(dict):
    def __init__(self, *a, **k):
        super().__init__(*a, **k)
        self.cambios = 0
    def __setitem__(self, k, v):
        self.cambios += 1
        super().__setitem__(k, v)
    def __missing__(self, k): return f"sin {k}"
    def mayores(self, n): return {k: v for k, v in self.items() if v > n}
r = Registro({"a": 1}, b=5)
r["c"] = 9
print(r, r["c"], r["zz"], r.cambios, len(r), "a" in r, sorted(r), r.get("q", 0), r.mayores(2), isinstance(r, dict))
for k, v in r.items(): print(k, v)
del r["a"]; print(list(r.keys()), dict(r), r.pop("b"), r.pop("nada", None))
class Pila(list):
    def tope(self): return self[-1]
    def append(self, x):
        print("entra", x)
        super().append(x)
p = Pila([1, 2]); p.append(3); print(p, p.tope(), len(p), p[0], sum(p), [x * 2 for x in p], 2 in p, p[1:])
class Unicos(set):
    def agregar(self, x): self.add(x); return self
print(sorted(Unicos([1, 2]).agregar(2).agregar(7)), len(Unicos("aab")))
class AttrDict(dict):
    def __getattr__(self, n):
        try: return self[n]
        except KeyError: raise AttributeError(n)
c = AttrDict(x=1); print(c.x, getattr(c, "y", "no"))
def contar(f):
    @functools.wraps(f)
    def g(self, *a, **k):
        g.veces += 1
        return f(self, *a, **k)
    g.veces = 0
    return g
def aviso(texto):
    def deco(f):
        def g(*a, **k):
            print(texto, f.__name__); return f(*a, **k)
        return g
    return deco
class Servicio:
    def __init__(self, n): self.n = n
    @contar
    def saludar(self, a, b=2): return f"{self.n} {a} {b}"
    @aviso("llama")
    def doble(self, x): return x * 2
    def _lee(self): return self.n.upper()
    def _pone(self, v): self.n = v
    nombre = property(_lee, _pone)
s = Servicio("ana"); print(s.saludar(1), s.saludar(1, b=3), s.doble(4), s.nombre)
def rapido(b):
    if b:
        def f(x): return x + 1
    else:
        def f(x): return x - 1
    return f(10)
print(rapido(True), rapido(False))
try:
    import inexistente
    def calcula(x): return inexistente.f(x)
except ImportError:
    def calcula(x): return x * 100
print(calcula(2))
def cuenta(): cuenta.n += 1; return cuenta.n
cuenta.n = 0; cuenta(); print(cuenta(), cuenta.n)
ERRORES = (ValueError, KeyError)
def intenta(f, errores=ERRORES):
    try: return f()
    except errores as e: return f"atrapado {type(e).__name__}"
    except (ZeroDivisionError, TypeError): return "otro"
print(intenta(lambda: int("x")), intenta(lambda: {}["a"]), intenta(lambda: 1 / 0), intenta(lambda: 1 / 0, ZeroDivisionError))
P = re.compile(r"""
    (?P<clave>\w+)  # la clave
    \s*=\s*
    (?P<valor>.+)
""", re.VERBOSE | re.IGNORECASE)
m = P.match("Nombre = Ana"); print(m["clave"], m.group("valor"), P.sub("x", "a=b"), re.split(r"(,)", "a,b"), re.sub("A", "z", "aAa", flags=re.I, count=2))
s = slice(1, 3); print([1, 2, 3, 4][s], "hola"[slice(None, 2)], s)
l = [1, 2, 3, 4, 5]; l[1:3] = [9]; print(l); del l[::2]; print(l); l[:0] = [7, 8]; print(l)
agrega = l.append; agrega(1); print(l, list(map(str.upper, "ab")), list(map(int.__add__, [1], [2])))
print((1 + 2j) * (3 - 1j), abs(3 + 4j), (2j) ** 2, complex(1, -1).conjugate())
from fractions import Fraction
print(Fraction(1, 3) + Fraction(1, 6), Fraction(3, 4) * 2, Fraction(1, 2) == 0.5, repr(Fraction(2, 4)))
