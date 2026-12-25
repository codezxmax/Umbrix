from util import textos

_PORCENTAJE = 5


def _parte(n):
    return n * _PORCENTAJE / 100


class Cliente:
    def __init__(self, nombre):
        self.nombre = nombre

    def saludo(self):
        return "Hola " + textos.titulo(self.nombre)

    def descuento(self, monto):
        return _parte(monto)
