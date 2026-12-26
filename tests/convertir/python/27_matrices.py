def multiplicar(a, b):
    filas, cols, comun = len(a), len(b[0]), len(b)
    r = [[0] * cols for _ in range(filas)]
    for i in range(filas):
        for j in range(cols):
            for k in range(comun):
                r[i][j] += a[i][k] * b[k][j]
    return r

a = [[1, 2], [3, 4]]
b = [[5, 6], [7, 8]]
print(multiplicar(a, b))
transpuesta = [list(f) for f in zip(*a)] if False else [[a[j][i] for j in range(2)] for i in range(2)]
print(transpuesta)
tablero = [["." for _ in range(5)] for _ in range(3)]
tablero[1][2] = "#"
for fila in tablero:
    print("".join(fila))
identidad = [[1 if i == j else 0 for j in range(3)] for i in range(3)]
print(identidad)
def vida(t):
    alto, ancho = len(t), len(t[0])
    nuevo = []
    for y in range(alto):
        fila = []
        for x in range(ancho):
            vecinos = 0
            for dy in (-1, 0, 1):
                for dx in (-1, 0, 1):
                    if (dy or dx) and 0 <= y + dy < alto and 0 <= x + dx < ancho:
                        vecinos += t[y + dy][x + dx]
            fila.append(1 if vecinos == 3 or (vecinos == 2 and t[y][x]) else 0)
        nuevo.append(fila)
    return nuevo
t = [[0, 1, 0], [0, 1, 0], [0, 1, 0]]
print(vida(t))
