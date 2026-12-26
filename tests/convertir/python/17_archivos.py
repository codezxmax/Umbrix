import os

ruta = "prueba_convertir.txt"
with open(ruta, "w") as f:
    f.write("primera línea\n")
    f.write("segunda línea\n")
    for i in range(3):
        f.write(f"{i}\n")
with open(ruta) as f:
    contenido = f.read()
print(contenido, end="")
print(len(contenido.split("\n")))
with open(ruta, "a", encoding="utf-8") as f:
    f.write("final")
with open(ruta, "r") as archivo:
    for numero, linea in enumerate(archivo, 1):
        print(numero, linea.strip())
with open(ruta) as f:
    lineas = f.readlines()
print(len(lineas), repr(lineas[0]))
print(os.path.exists(ruta), os.path.basename("/a/b.txt"))
os.remove(ruta)
print(os.path.exists(ruta))
try:
    open("no_existe_123.txt")
except FileNotFoundError:
    print("no está")
