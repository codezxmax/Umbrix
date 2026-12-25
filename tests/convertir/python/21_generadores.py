def pares(limite):
    n = 0
    while n < limite:
        yield n
        n += 2

for p in pares(7):
    print(p)
print(list(pares(5)), sum(pares(10)))

def aplanar(lista):
    for x in lista:
        if isinstance(x, list):
            yield from aplanar(x)
        else:
            yield x

print(list(aplanar([1, [2, [3, 4]], 5])))
cuadrados = (x * x for x in range(5))
print(sum(cuadrados))
