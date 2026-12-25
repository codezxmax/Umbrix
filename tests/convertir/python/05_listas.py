numeros = [5, 3, 8, 1]
numeros.append(9)
numeros.insert(1, 7)
numeros.extend([2, 2])
print(numeros, len(numeros))
print(numeros.pop(), numeros.pop(0), numeros)
numeros.remove(8)
print(numeros.index(1), numeros.count(2), 3 in numeros)
numeros.sort()
print(numeros)
numeros.sort(reverse=True)
print(numeros)
numeros.reverse()
print(numeros, sorted([3, 1, 2]), sorted(["b", "a"], reverse=True))
copia = numeros[:]
copia[0] = 100
print(numeros[0], copia[0], numeros[-1], numeros[1:3], numeros[-2:])
print(sum(numeros), min(numeros), max(numeros))
matriz = [[1, 2, 3], [4, 5, 6]]
print(matriz[1][2], [fila[0] for fila in matriz])
for fila in matriz:
    print(" ".join(str(x) for x in fila))
print([0] * 5, [1, 2] + [3], list(range(5)), list(range(10, 0, -3)))
del numeros[0]
print(numeros, [], [None, True, "x", 1.0])
a, b, *resto = [1, 2, 3, 4]
print(a, b, resto)
primero, *medio, ultimo = [1, 2, 3, 4, 5]
print(primero, medio, ultimo)
numeros.clear()
print(numeros, not numeros)
