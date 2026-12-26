from .cliente import Cliente


class Vip(Cliente):
    def descuento(self, monto):
        return super().descuento(monto) + 10


def crear_vip(nombre):
    return Vip(nombre)
