"""Una tienda en varios archivos."""
from util.precios import con_iva, Carro, IVA as impuesto
from modelos import Cliente, crear_vip
import util.textos as t
import util.precios
from collections import Counter
import json

total = 0
for i in range(2):
    total += i

carro = Carro().agregar("pan", 1000, 3).agregar("leche", 900)
print(f"Total: {carro.total:,} con IVA {con_iva(carro.total)}")
conteo = Counter(n[0] for n, _, _ in carro.lineas)
print(conteo.most_common(1), json.dumps({"n": len(carro.lineas)}))
clientes = [Cliente("Ana"), crear_vip("Beto")]
for c in clientes:
    print(c.saludo(), c.descuento(100), t.titulo(c.nombre))
print(util.precios.con_iva(10), impuesto, total)
print(t.partir("uno dos"), util.precios.registro)


class Gerente(Cliente):
    def saludo(self):
        return super().saludo() + " (gerente)"


print(Gerente("Caro").saludo(), Gerente("Caro").descuento(50))
