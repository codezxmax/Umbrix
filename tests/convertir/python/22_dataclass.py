from dataclasses import dataclass, field
from typing import List, Optional

@dataclass
class Producto:
    nombre: str
    precio: float
    cantidad: int = 1

    def total(self) -> float:
        return self.precio * self.cantidad

@dataclass
class Carrito:
    productos: List[Producto] = field(default_factory=list)
    cupon: Optional[str] = None

    def agregar(self, p: Producto) -> None:
        self.productos.append(p)

    @property
    def total(self) -> float:
        return sum(p.total() for p in self.productos)

carrito = Carrito()
carrito.agregar(Producto("Pan", 1.5, 2))
carrito.agregar(Producto("Leche", 0.75))
print(carrito.total, len(carrito.productos), carrito.cupon)
print(carrito.productos[0])
print(Producto("a", 1.0) == Producto("a", 1.0))
