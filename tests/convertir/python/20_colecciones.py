from collections import Counter, defaultdict, deque, namedtuple

c = Counter("mississippi")
print(c["s"], c["z"], c.most_common(2))
palabras = "el perro y el gato y el loro".split()
frecuencia = Counter(palabras)
for palabra, veces in frecuencia.most_common(2):
    print(palabra, veces)
grupos = defaultdict(list)
for p in palabras:
    grupos[len(p)].append(p)
print(sorted(grupos.keys()), grupos[5])
cuentas = defaultdict(int)
for p in palabras:
    cuentas[p] += 1
print(cuentas["el"], dict(cuentas))
cola = deque([1, 2, 3])
cola.append(4)
cola.appendleft(0)
print(cola.popleft(), cola.pop(), len(cola))
Punto = namedtuple("Punto", ["x", "y"])
p = Punto(3, y=4)
print(p.x + p.y, p)
