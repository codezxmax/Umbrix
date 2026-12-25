class Cliente:
    def __init__(self, nombre, saldo=0):
        self.nombre = nombre
        self.saldo = saldo

    def descuento(self, monto):
        return monto * 5 / 100


class Vip(Cliente):
    def descuento(self, monto):
        self.usos = 1
        return super().descuento(monto) + 10


class Oro(Vip):
    pass


for c in [Cliente("Ana"), Vip("Beto", 5), Oro("Caro", saldo=7)]:
    print(c.nombre, c.saldo, c.descuento(100), type(c).__name__)


def calcular(x):
    return x * 3


class Plata(Oro):
    def __init__(self, nombre):
        super().__init__(nombre, 9)
        self.extra = calcular(self.saldo)
        self.lista = [self.nombre]


class Bronce(Plata):
    def __init__(self):
        super().__init__("Dani")
        self.lista.append(calcular(2))


p = Plata("Eva")
print(p.nombre, p.saldo, p.extra, p.lista, Bronce().lista, Bronce().descuento(20))
