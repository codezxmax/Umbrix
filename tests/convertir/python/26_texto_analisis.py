texto = """Había una vez un programa
que contaba palabras. El programa contaba
bien, y contaba rápido."""

lineas = texto.split("\n")
print(len(lineas))
palabras = texto.lower().replace(".", "").replace(",", "").split()
print(len(palabras), len(set(palabras)))
conteo = {}
for p in palabras:
    if p in conteo:
        conteo[p] += 1
    else:
        conteo[p] = 1
mas = sorted(conteo.items(), key=lambda x: (-x[1], x[0]))[:3]
for palabra, n in mas:
    print(f"{palabra}: {n}")
vocales = sum(1 for c in texto.lower() if c in "aeiouáéíóú")
print("vocales:", vocales)
def es_palindromo(s):
    limpio = "".join(c for c in s.lower() if c.isalnum())
    return limpio == limpio[::-1]
print(es_palindromo("Anita lava la tina"), es_palindromo("hola"))
def cesar(mensaje, clave):
    salida = ""
    for c in mensaje:
        if c.isalpha():
            base = ord("A") if c.isupper() else ord("a")
            salida += chr((ord(c) - base + clave) % 26 + base)
        else:
            salida += c
    return salida
secreto = cesar("Hola Mundo", 3)
print(secreto, cesar(secreto, -3))
