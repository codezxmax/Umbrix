def es_primo(n):
    if n < 2:
        return False
    i = 2
    while i * i <= n:
        if n % i == 0:
            return False
        i += 1
    return True

def criba(limite):
    marcas = [True] * (limite + 1)
    marcas[0] = marcas[1] = False
    for i in range(2, int(limite ** 0.5) + 1):
        if marcas[i]:
            for j in range(i * i, limite + 1, i):
                marcas[j] = False
    return [i for i, es in enumerate(marcas) if es]

print([n for n in range(30) if es_primo(n)])
print(criba(50))

def factores(n):
    resultado = []
    d = 2
    while n > 1:
        while n % d == 0:
            resultado.append(d)
            n //= d
        d += 1
    return resultado

print(factores(360), factores(97))

def mcd(a, b):
    while b:
        a, b = b, a % b
    return a

print(mcd(48, 18), 48 * 18 // mcd(48, 18))
