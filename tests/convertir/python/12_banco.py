class SaldoInsuficiente(Exception):
    pass

class Cuenta:
    def __init__(self, titular, saldo=0):
        self.titular = titular
        self.saldo = saldo
        self.movimientos = []

    def depositar(self, monto):
        if monto <= 0:
            raise ValueError("El monto debe ser positivo")
        self.saldo += monto
        self.movimientos.append(("depósito", monto))

    def retirar(self, monto):
        if monto > self.saldo:
            raise SaldoInsuficiente(f"Faltan {monto - self.saldo}")
        self.saldo -= monto
        self.movimientos.append(("retiro", monto))

cuenta = Cuenta("Ana", 100)
cuenta.depositar(50)
try:
    cuenta.retirar(500)
except SaldoInsuficiente as e:
    print("Error:", e)
try:
    cuenta.depositar(-1)
except ValueError as error:
    print(f"Valor: {error}")
cuenta.retirar(30)
print(cuenta.titular, cuenta.saldo)
for tipo, monto in cuenta.movimientos:
    print(f"- {tipo}: {monto}")
