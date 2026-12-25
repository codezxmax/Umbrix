punto = (3, 4)
x, y = punto
print(punto, x, y, punto[0], len(punto))
print((1,), (), ("a", 2.5, None))
x, y = y, x
print(x, y)
def minmax(lista):
    return min(lista), max(lista)
menor, mayor = minmax([4, 8, 1])
print(menor, mayor, minmax([2, 3]))
pares = [(1, "uno"), (2, "dos")]
for n, texto in pares:
    print(n, texto)
print(pares, dict([("a", 1), ("b", 2)]))
print(sorted([(2, "b"), (1, "z"), (2, "a")]))
print(list(zip([1, 2, 3], ["a", "b", "c"])))
for i, (a, b) in enumerate(pares):
    print(i, a, b)
print((1, 2) + (3,), (1, 2) == (1, 2), (1, 2) < (1, 3))
a = b = 5
a += 1
print(a, b)
