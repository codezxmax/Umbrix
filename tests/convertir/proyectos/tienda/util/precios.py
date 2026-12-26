"""Precios de la tienda."""
import math
IVA = 0.19
total = "no soy el otro total"
registro = []


def _redondear(x):
    return math.floor(x * 100 + 0.5) / 100


def con_iva(precio: float) -> float:
    """El precio con impuesto."""
    registro.append(precio)
    return _redondear(precio * (1 + IVA))


class Carro:
    def __init__(self):
        self.lineas = []

    def agregar(self, nombre, precio, cantidad=1):
        self.lineas.append((nombre, precio, cantidad))
        return self

    @property
    def total(self):
        return sum(p * c for _, p, c in self.lineas)


if __name__ == "__main__":
    print("probando", con_iva(1))
