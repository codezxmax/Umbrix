inventario = []

def agregar(nombre, precio, cantidad):
    inventario.append({"nombre": nombre, "precio": precio, "cantidad": cantidad})

def buscar(nombre):
    for item in inventario:
        if item["nombre"].lower() == nombre.lower():
            return item
    return None

def vender(nombre, cantidad):
    item = buscar(nombre)
    if item is None:
        print(f"No existe {nombre}")
        return False
    if item["cantidad"] < cantidad:
        print(f"Stock insuficiente de {nombre}: {item['cantidad']}")
        return False
    item["cantidad"] -= cantidad
    print(f"Vendidos {cantidad} de {nombre} por ${item['precio'] * cantidad:.2f}")
    return True

agregar("Lápiz", 0.5, 100)
agregar("Cuaderno", 2.25, 20)
vender("lápiz", 10)
vender("Cuaderno", 50)
vender("Goma", 1)
valor = sum(i["precio"] * i["cantidad"] for i in inventario)
print(f"Valor total: {valor}")
for i, item in enumerate(inventario, 1):
    print(i, item["nombre"], item["cantidad"])
