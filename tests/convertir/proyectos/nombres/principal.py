# Los mismos nombres en varios archivos.
import circulo as c, cuadrado
from circulo import area
from cuadrado import area as area_cuadrada, Figura
from circulo import Figura as Redonda
import comun


def total():
    return comun.total() + 1


class Mia(Figura):
    def __init__(self, x):
        super().__init__(x)
        self.extra = area(1)


def usa(area):
    return area * 2


print(area(1), area_cuadrada(2), c.area(3), cuadrado.area(4), usa(5))
print(Figura(1).nombre(), Redonda(2).nombre(), Mia(3).nombre(), Mia(3).extra)
print(total(), comun.total(), [area for area in range(3)])
comun.lista.append(1)
print(comun.cuantos(), c.LADOS, cuadrado.LADOS)
if __name__ == "__main__":
    print("fin")
