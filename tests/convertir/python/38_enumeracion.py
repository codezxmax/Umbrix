from enum import Enum

class Color(Enum):
    ROJO = 1
    VERDE = 2
    AZUL = 3

def describir(c):
    if c == Color.ROJO:
        return "cálido"
    elif c in (Color.VERDE, Color.AZUL):
        return "frío"

print(Color.ROJO.name, Color.VERDE.value, describir(Color.AZUL), describir(Color.ROJO))
for c in Color:
    print(c.name, c.value)
favorito = Color.VERDE
print(favorito, favorito.name, favorito == Color.VERDE)
