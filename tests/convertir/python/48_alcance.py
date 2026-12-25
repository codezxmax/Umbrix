x = 1
def f():
    x = 2
    def g():
        return x + 1
    return g()
print(f(), x)
if True:
    mensaje = "definida adentro"
print(mensaje)
for i in range(3):
    ultimo = i
print(ultimo, i)
try:
    valor = 10
except Exception:
    valor = 0
print(valor)
lista = [1, 2, 3]
def cambiar(l):
    l.append(4)
    l = [9]
    return l
print(cambiar(lista), lista)
texto = "a"
map_ = {"text": 1}
text = "nombre ocupado"
len_ = 5
dar = 3
si = "sí"
print(text, map_["text"], dar, si, len(text), len_)
def con_defecto(n, veces=2):
    n = n * veces
    veces += 1
    return n, veces
print(con_defecto(3), con_defecto(3, 5))
