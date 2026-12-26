class Nodo:
    def __init__(self, valor):
        self.valor = valor
        self.siguiente = None

class Lista:
    def __init__(self):
        self.cabeza = None
        self.largo = 0

    def agregar(self, valor):
        nuevo = Nodo(valor)
        if self.cabeza is None:
            self.cabeza = nuevo
        else:
            actual = self.cabeza
            while actual.siguiente:
                actual = actual.siguiente
            actual.siguiente = nuevo
        self.largo += 1

    def invertir(self):
        anterior = None
        actual = self.cabeza
        while actual:
            siguiente = actual.siguiente
            actual.siguiente = anterior
            anterior = actual
            actual = siguiente
        self.cabeza = anterior

    def a_lista(self):
        r = []
        actual = self.cabeza
        while actual is not None:
            r.append(actual.valor)
            actual = actual.siguiente
        return r

l = Lista()
for v in [1, 2, 3]:
    l.agregar(v)
print(l.a_lista(), l.largo)
l.invertir()
print(l.a_lista())

class Arbol:
    def __init__(self, valor):
        self.valor = valor
        self.izq = None
        self.der = None
    def insertar(self, v):
        if v < self.valor:
            if self.izq:
                self.izq.insertar(v)
            else:
                self.izq = Arbol(v)
        else:
            if self.der:
                self.der.insertar(v)
            else:
                self.der = Arbol(v)
    def recorrer(self):
        r = []
        if self.izq:
            r += self.izq.recorrer()
        r.append(self.valor)
        if self.der:
            r += self.der.recorrer()
        return r
raiz = Arbol(50)
for v in [30, 70, 20, 40, 60, 80]:
    raiz.insertar(v)
print(raiz.recorrer())
