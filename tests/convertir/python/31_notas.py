estudiantes = {
    "Ana": [6.5, 7.0, 5.8],
    "Luis": [4.0, 3.5, 5.0],
    "Eva": [],
}

def promedio(notas):
    if not notas:
        return 0
    return sum(notas) / len(notas)

for nombre, notas in estudiantes.items():
    p = promedio(notas)
    estado = "aprobado" if p >= 4 else "reprobado"
    print(f"{nombre:<6} {p:5.2f} {estado}")
mejor = max(estudiantes, key=lambda n: promedio(estudiantes[n]))
print("Mejor:", mejor)
todas = [n for notas in estudiantes.values() for n in notas]
print(f"Total de notas: {len(todas)}, promedio general: {promedio(todas):.3f}")
aprobados = [n for n in estudiantes if promedio(estudiantes[n]) >= 4]
print(aprobados)
