datos = """nombre,edad,ciudad
Ana,30,Talca
Leo,25,Curicó
Eva,41,Linares"""

filas = [linea.split(",") for linea in datos.splitlines()]
cabecera = filas[0]
registros = [dict(zip(cabecera, f)) for f in filas[1:]]
for r in registros:
    print(r["nombre"], int(r["edad"]) * 2, r["ciudad"].upper())
print(registros[0])
promedio = sum(int(r["edad"]) for r in registros) / len(registros)
print(f"{promedio:.1f}")
salida = ",".join(cabecera) + "\n"
for r in sorted(registros, key=lambda r: int(r["edad"])):
    salida += ",".join(r[c] for c in cabecera) + "\n"
print(salida, end="")
