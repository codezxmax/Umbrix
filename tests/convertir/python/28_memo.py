memo = {}
def fib(n):
    if n in memo:
        return memo[n]
    if n < 2:
        return n
    memo[n] = fib(n - 1) + fib(n - 2)
    return memo[n]

print(fib(50), len(memo))

def hanoi(n, origen, destino, auxiliar, pasos):
    if n == 0:
        return
    hanoi(n - 1, origen, auxiliar, destino, pasos)
    pasos.append((origen, destino))
    hanoi(n - 1, auxiliar, destino, origen, pasos)

pasos = []
hanoi(3, "A", "C", "B", pasos)
print(len(pasos), pasos[:3])

def mochila(pesos, valores, capacidad):
    n = len(pesos)
    tabla = [[0] * (capacidad + 1) for _ in range(n + 1)]
    for i in range(1, n + 1):
        for w in range(capacidad + 1):
            if pesos[i - 1] <= w:
                tabla[i][w] = max(valores[i - 1] + tabla[i - 1][w - pesos[i - 1]], tabla[i - 1][w])
            else:
                tabla[i][w] = tabla[i - 1][w]
    return tabla[n][capacidad]

print(mochila([1, 3, 4, 5], [1, 4, 5, 7], 7))
