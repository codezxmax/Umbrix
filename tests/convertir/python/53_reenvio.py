import functools
def traza(nombre):
    def deco(f):
        @functools.wraps(f)
        def dentro(*args, **kwargs):
            print(f"-> {nombre} {f.__name__} {args} {sorted(kwargs.items())}")
            r = f(*args, **kwargs)
            print(f"<- {r}")
            return r
        return dentro
    return deco

@traza("uno")
def sumar(a, b, c=0, *resto, extra=1, **otros):
    """Suma de todo."""
    return a + b + c + sum(resto) + extra + sum(otros.values())

print(sumar(1, 2))
print(sumar(1, 2, 3, 4, 5, extra=10, z=100))
args = (1, 2, 3)
kw = {"extra": 5, "w": 7}
print(sumar(*args, **kw))
print(sumar(*args, 9, **{**kw, "q": 1}))
print(sumar.__name__)

def reenviar(*a, **k):
    return mostrar(*a, **k)
def mostrar(x, y=2, *, z=3):
    return (x, y, z)
print(reenviar(1), reenviar(1, z=9), reenviar(1, 5, z=0))

def contar(*, a=1, b=2): return a - b
print(contar(b=5), contar(a=3))
memo = {}
def memorizar(f):
    def g(*args):
        if args not in memo:
            memo[args] = f(*args)
        return memo[args]
    return g
@memorizar
def lento(a, b): 
    print("calculo", a, b)
    return a * b
print(lento(2, 3), lento(2, 3), lento(3, 2))
class Punto:
    def __init__(self, *coords, **datos):
        self.coords = coords
        self.__dict__.update(datos)
p = Punto(1, 2, 3, color="rojo")
print(p.coords, p.color, len(p.coords))
print((lambda *n, **k: (len(n), len(k)))(1, 2, a=1))
