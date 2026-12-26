class Figura:
    def __init__(self, nombre):
        self.nombre = nombre

    def area(self):
        raise NotImplementedError("falta area")

    def describir(self):
        return f"{self.nombre} con área {self.area():.2f}"

class Circulo(Figura):
    def __init__(self, radio):
        super().__init__("Círculo")
        self.radio = radio

    def area(self):
        return 3.14159 * self.radio ** 2

class Cuadrado(Figura):
    def __init__(self, lado):
        super().__init__("Cuadrado")
        self.lado = lado

    def area(self):
        return self.lado ** 2

figuras = [Circulo(1.5), Cuadrado(4)]
for f in figuras:
    print(f.describir())
print(f"Total: {sum(f.area() for f in figuras):.3f}")
try:
    Figura("nada").describir()
except NotImplementedError as e:
    print("Error:", e)
