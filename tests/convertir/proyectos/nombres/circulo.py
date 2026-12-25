from comun import doble, _privada
LADOS = 0


def area(r):
    return doble(r) + _privada(r)


class Figura:
    def __init__(self, r):
        self.r = r

    def nombre(self):
        return f"círculo {self.r}"
