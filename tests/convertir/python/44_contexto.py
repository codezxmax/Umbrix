class Registro:
    def __init__(self, nombre):
        self.nombre = nombre
    def __enter__(self):
        print("entra", self.nombre)
        return self
    def __exit__(self, tipo, valor, traza):
        print("sale", self.nombre)
        return False
    def anotar(self, texto):
        print("  -", texto)

with Registro("uno") as r:
    r.anotar("hola")
    r.anotar("chao")
try:
    with Registro("dos"):
        raise ValueError("falló")
except ValueError as e:
    print("atrapado:", e)
