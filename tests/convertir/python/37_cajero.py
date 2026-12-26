class Cajero:
    BILLETES = [20000, 10000, 5000, 2000, 1000]

    def __init__(self):
        self.entregas = 0

    def dar(self, monto):
        if monto % 1000 != 0:
            raise ValueError("solo múltiplos de 1000")
        resultado = {}
        for b in self.BILLETES:
            n, monto = divmod(monto, b)
            if n:
                resultado[b] = n
        self.entregas += 1
        return resultado

c = Cajero()
print(c.dar(38000))
print(c.dar(3000), c.entregas)
try:
    c.dar(1500)
except ValueError as e:
    print(e)
