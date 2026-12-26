class Vector:
    def __init__(self, x, y):
        self.x = x
        self.y = y

    def __add__(self, otro):
        return Vector(self.x + otro.x, self.y + otro.y)

    def __sub__(self, otro):
        return Vector(self.x - otro.x, self.y - otro.y)

    def __mul__(self, n):
        return Vector(self.x * n, self.y * n)

    def __eq__(self, otro):
        return self.x == otro.x and self.y == otro.y

    def __len__(self):
        return 2

    def __getitem__(self, i):
        return self.x if i == 0 else self.y

    def __str__(self):
        return f"({self.x}, {self.y})"

a = Vector(1, 2)
b = Vector(3, 4)
print(a + b, b - a, a * 3, a == Vector(1, 2), a == b, len(a), a[1])

class Pila:
    def __init__(self):
        self._datos = []
    def meter(self, x):
        self._datos.append(x)
    def sacar(self):
        if not self._datos:
            raise IndexError("pila vacía")
        return self._datos.pop()
    def __len__(self):
        return len(self._datos)
    def __contains__(self, x):
        return x in self._datos
    def __iter__(self):
        return iter(self._datos)

p = Pila()
for i in range(3):
    p.meter(i * 10)
print(len(p), 10 in p, list(p), p.sacar(), len(p))
for x in p:
    print(x)
try:
    while True:
        p.sacar()
except IndexError as e:
    print("fin:", e)
