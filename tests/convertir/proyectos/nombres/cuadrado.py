from comun import doble
LADOS = 4


def area(lado):
    return doble(lado) * lado


class Figura:
    def __init__(self, lado):
        self.lado = lado

    def nombre(self):
        return f"cuadrado {self.lado} de {area(self.lado)}"
