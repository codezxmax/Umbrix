class Rectangulo:
    creados = 0

    def __init__(self, ancho, alto):
        self.ancho = ancho
        self.alto = alto
        Rectangulo.creados += 1

    @property
    def area(self):
        return self.ancho * self.alto

    @staticmethod
    def cuadrado(lado):
        return Rectangulo(lado, lado)

    @classmethod
    def desde_texto(cls, texto):
        a, b = texto.split("x")
        return cls(int(a), int(b))

    def __eq__(self, otro):
        return self.area == otro.area

    def __lt__(self, otro):
        return self.area < otro.area

    def __repr__(self):
        return f"Rect({self.ancho}, {self.alto})"

r = Rectangulo(2, 3)
print(r.area, r, Rectangulo.cuadrado(4).area, Rectangulo.desde_texto("5x6"))
print(r == Rectangulo(3, 2), r < Rectangulo(9, 9), Rectangulo.creados)
print(sorted([Rectangulo(3, 3), r, Rectangulo(1, 1)]))
