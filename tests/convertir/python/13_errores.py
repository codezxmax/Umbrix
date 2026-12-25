def dividir(a, b):
    try:
        return a / b
    except ZeroDivisionError:
        return "no se puede"

print(dividir(6, 3), dividir(1, 0))
for texto in ["12", "x1", "7"]:
    try:
        n = int(texto)
    except ValueError as e:
        print("mal:", e)
    else:
        print("bien:", n)
    finally:
        print("listo")
try:
    [1, 2][5]
except (IndexError, KeyError) as e:
    print("índice:", e)
try:
    {"a": 1}["b"]
except KeyError as e:
    print("clave:", e)
try:
    try:
        raise RuntimeError("adentro")
    except ValueError:
        print("no pasa")
except RuntimeError as e:
    print("afuera:", e, type(e).__name__)
def revisar(x):
    if not isinstance(x, int):
        raise TypeError("se esperaba un entero")
    assert x > 0, "debe ser positivo"
    return x
for v in [5, "a", -1]:
    try:
        print(revisar(v))
    except TypeError as e:
        print("tipo:", e)
    except AssertionError as e:
        print("afirmación:", e)
def con_final():
    try:
        return "valor"
    finally:
        print("siempre")
print(con_final())
