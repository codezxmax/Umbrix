"""Acciones con su comentario, que es como se escriben casi todas."""


def signo(n):
    """Dice el signo."""
    if n > 0:
        cual = "más"
    elif n < 0:
        cual = "menos"
    else:
        cual = "cero"
    return cual


def leer(texto):
    '''Lee un número,
    o da -1.
    '''
    try:
        numero = int(texto)
    except ValueError:
        numero = -1
    for i in range(3):
        ultimo = numero + i
    total = 0
    while total < ultimo:
        total += 1
        mitad = total / 2
    return numero, ultimo, mitad


try:
    import json
except ImportError:
    json = None


class contador:
    """Una clase en minúscula."""

    def __init__(self, desde=7):
        """El inicio también."""
        self.n = desde + 0
        self.HTMLyMas = 1.e3

    def sumar(self):
        "Suma uno."
        self.n += 1
        return self


class _otro(contador):
    miNombreLargo = "de la clase"

    def ver(self):
        return _otro.miNombreLargo, isinstance(self, contador)


print(signo(3), signo(-1), signo(0), leer("5"), leer("x"))
print(json.dumps([contador().sumar().n, contador(1).n]), _otro(4).sumar().n, _otro().ver(), contador().HTMLyMas)
try:
    import yaml_que_no_esta as datos
except ImportError:
    import json as datos


class Nodo:
    def __init__(this, valor, siguiente=None):
        this.valor = valor
        this.siguiente = siguiente

    def cuantos(this):
        """Cuenta desde aquí."""
        if this.siguiente is None:
            return 1
        elif this.siguiente == 5:
            pass
        elif this.valor == 77:
            return 77
        return 1 + this.siguiente.cuantos()


def en_todos(crear, valores):
    """Una clase como valor."""
    return [crear(v).valor for v in valores]


n = Nodo(1, Nodo(2))
n.marca = "nueva"
print(datos.loads("[1, 2]"), n.cuantos(), n.marca, en_todos(Nodo, [3, 4]), type(n) == Nodo)
xs = [1, 2]
[print(x) for x in xs]
r = print("a") or 5
f = lambda x: print("l", x)
f(3)
print(r, [print("dentro")], print("b"))
xs and print("sí")
not xs or print("también")
print("no") if not xs else print("otro")
