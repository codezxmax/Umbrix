from collections import deque

grafo = {"A": ["B", "C"], "B": ["D"], "C": ["D", "E"], "D": ["F"], "E": ["F"], "F": []}

def bfs(inicio, fin):
    cola = deque([[inicio]])
    visitados = set()
    while cola:
        camino = cola.popleft()
        nodo = camino[-1]
        if nodo == fin:
            return camino
        if nodo not in visitados:
            visitados.add(nodo)
            for vecino in grafo[nodo]:
                nuevo = list(camino)
                nuevo.append(vecino)
                cola.append(nuevo)
    return None

print(bfs("A", "F"), bfs("F", "A"))

def dfs(nodo, vistos=None):
    if vistos is None:
        vistos = []
    vistos.append(nodo)
    for v in grafo[nodo]:
        if v not in vistos:
            dfs(v, vistos)
    return vistos

print(dfs("A"))

pesos = {"A": {"B": 1, "C": 4}, "B": {"C": 2, "D": 5}, "C": {"D": 1}, "D": {}}
def dijkstra(inicio):
    dist = {n: float("inf") for n in pesos}
    dist[inicio] = 0
    pendientes = list(pesos)
    while pendientes:
        actual = min(pendientes, key=lambda n: dist[n])
        pendientes.remove(actual)
        for vecino, peso in pesos[actual].items():
            if dist[actual] + peso < dist[vecino]:
                dist[vecino] = dist[actual] + peso
    return dist
print(dijkstra("A"))
