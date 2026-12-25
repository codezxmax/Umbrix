def clasificar(n):
    if n < 0:
        return "negativo"
    elif n == 0:
        return "cero"
    elif n % 2 == 0:
        return "par"
    else:
        return "impar"

for n in [-5, 0, 4, 7]:
    print(n, clasificar(n))
lista = []
texto = ""
if not lista and not texto:
    print("vacíos")
valor = None
if valor is None:
    print("nada")
nombre = valor or "anónimo"
print(nombre, 0 or 5, "" or "x", 3 and 4, [] or [1])
edad = 20
print("mayor" if edad >= 18 else "menor")
if edad > 18 and (edad < 30 or edad == 50) and not edad == 25:
    print("joven")
if lista:
    print("no se ve")
elif 5 > 3 > 1:
    print("encadenada")
print(bool([]), bool([0]), bool(""), bool("a"), bool(0), bool(0.0), bool(None))
