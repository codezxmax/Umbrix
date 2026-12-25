def ganador(t):
    lineas = [(0, 1, 2), (3, 4, 5), (6, 7, 8), (0, 3, 6), (1, 4, 7), (2, 5, 8), (0, 4, 8), (2, 4, 6)]
    for a, b, c in lineas:
        if t[a] != " " and t[a] == t[b] == t[c]:
            return t[a]
    return None

def mostrar(t):
    for i in range(0, 9, 3):
        print(" | ".join(t[i:i + 3]))
        if i < 6:
            print("-" * 9)

tablero = [" "] * 9
turno = "X"
for jugada in [4, 0, 2, 6, 3, 5, 1, 7, 8]:
    if tablero[jugada] == " ":
        tablero[jugada] = turno
        if ganador(tablero):
            break
        turno = "O" if turno == "X" else "X"
mostrar(tablero)
print("Ganador:", ganador(tablero) or "empate")
