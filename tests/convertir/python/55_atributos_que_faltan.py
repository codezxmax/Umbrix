class Base:
    tipo = "base"
    def __init__(self, x): self.x = x
    def saludar(self): return f"hola {self.x}"
    @classmethod
    def crear(cls, *a): return cls(*a)
    @staticmethod
    def doble(n): return n * 2
class Hija(Base):
    tipo = "hija"
    def __init__(self, x, y=0):
        super().__init__(x)
        self.y = y
    def __repr__(self): return f"{type(self).__name__}({self.x}, {self.y})"
o = Hija(1, 2)
for n in ["x", "y", "z"]:
    print(n, getattr(o, n, None), hasattr(o, n))
setattr(o, "z", 9); print(o.z, vars(o), o.__dict__)
print(getattr(o, "saludar")(), o.__class__.__name__, type(o) is Hija, type(o).__name__, Hija.__name__)
print(isinstance(o, Base), issubclass(Hija, Base), Hija.tipo, o.tipo, Base.tipo)
print(Hija.crear(5), Base.doble(4), Hija.doble(3), o.__class__(7, 8))
clases = {"b": Base, "h": Hija}
print(clases["h"](3).tipo, [c.__name__ for c in clases.values()])
def fabrica(cls, *a, **k): return cls(*a, **k)
print(fabrica(Hija, 1, y=4), fabrica(list, (1, 2)), fabrica(int, "7"))
metodo = o.saludar; print(metodo())
f = Hija.saludar; print(f(o))
class Conf:
    def __init__(self): self._d = {}
    def __getattr__(self, n):
        if n.startswith("_"): raise AttributeError(n)
        return self._d.get(n, "nada")
    def __setitem__(self, k, v): self._d[k] = v
    def __getitem__(self, k): return self._d[k]
    def __contains__(self, k): return k in self._d
    def __len__(self): return len(self._d)
    def __call__(self, a): return a + 1
c = Conf(); c["a"] = 5; print(c.a, c.b, c["a"], "a" in c, len(c), c(4), callable(c), bool(c))
print(o.__doc__)
