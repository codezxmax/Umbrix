class Animal:
    """Un animal cualquiera"""
    patas = 4

    def __init__(self, nombre, sonido="..."):
        self.nombre = nombre
        self.sonido = sonido
        self.amigos = []

    def hablar(self):
        return f"{self.nombre} dice {self.sonido}"

    def hacer_amigo(self, otro):
        self.amigos.append(otro.nombre)
        return len(self.amigos)

    def __str__(self):
        return f"Animal({self.nombre})"

class Perro(Animal):
    def __init__(self, nombre):
        super().__init__(nombre, "guau")
        self.trucos = 0

    def hablar(self):
        self.trucos += 1
        return super().hablar() + "!"

gato = Animal("Michi", sonido="miau")
perro = Perro("Toby")
print(gato, gato.hablar(), perro.hablar(), perro.trucos)
print(gato.hacer_amigo(perro), gato.amigos, perro.amigos)
print(Animal.patas, perro.patas, isinstance(perro, Animal), isinstance(gato, Perro))
for a in [gato, perro]:
    print(a.hablar())
