from typing import Dict, List, Optional, Tuple

def contar(palabras: List[str]) -> Dict[str, int]:
    resultado: Dict[str, int] = {}
    for p in palabras:
        resultado[p] = resultado.get(p, 0) + 1
    return resultado

def buscar(datos: Dict[str, int], clave: str) -> Optional[int]:
    return datos.get(clave)

def rango(valores: List[int]) -> Tuple[int, int]:
    return min(valores), max(valores)

def es_mayor(edad: int, limite: int = 18) -> bool:
    return edad >= limite

conteo = contar(["a", "b", "a"])
print(conteo, buscar(conteo, "a"), buscar(conteo, "z"))
print(rango([3, 1, 2]), es_mayor(20), es_mayor(20, limite=21))
encontrado = buscar(conteo, "b")
if encontrado is not None:
    print(encontrado + 1)
