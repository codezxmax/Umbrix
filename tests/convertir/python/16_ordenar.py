personas = [
    {"nombre": "Ana", "edad": 30},
    {"nombre": "Leo", "edad": 25},
    {"nombre": "Eva", "edad": 30},
]
por_edad = sorted(personas, key=lambda p: p["edad"])
print([p["nombre"] for p in por_edad])
por_dos = sorted(personas, key=lambda p: (-p["edad"], p["nombre"]))
print([p["nombre"] for p in por_dos])
personas.sort(key=lambda p: p["nombre"], reverse=True)
print([p["nombre"] for p in personas])
print(max(personas, key=lambda p: p["edad"])["nombre"], min(personas, key=lambda p: p["edad"])["nombre"])
palabras = ["pera", "Uva", "kiwi", "Manzana"]
print(sorted(palabras), sorted(palabras, key=str.lower), sorted(palabras, key=len))
def burbuja(lista):
    n = len(lista)
    for i in range(n):
        for j in range(0, n - i - 1):
            if lista[j] > lista[j + 1]:
                lista[j], lista[j + 1] = lista[j + 1], lista[j]
    return lista
print(burbuja([64, 34, 25, 12, 22, 11, 90]))
def quicksort(l):
    if len(l) <= 1:
        return l
    pivote = l[len(l) // 2]
    menores = [x for x in l if x < pivote]
    iguales = [x for x in l if x == pivote]
    mayores = [x for x in l if x > pivote]
    return quicksort(menores) + iguales + quicksort(mayores)
print(quicksort([3, 6, 8, 10, 1, 2, 1]))
def busqueda_binaria(lista, objetivo):
    izq, der = 0, len(lista) - 1
    while izq <= der:
        medio = (izq + der) // 2
        if lista[medio] == objetivo:
            return medio
        elif lista[medio] < objetivo:
            izq = medio + 1
        else:
            der = medio - 1
    return -1
print(busqueda_binaria([1, 3, 5, 7, 9], 7), busqueda_binaria([1, 3], 4))
