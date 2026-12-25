from functools import reduce

nums = [1, 2, 3, 4, 5]
print(reduce(lambda a, b: a * b, nums), reduce(lambda a, b: a + b, nums, 100))
componer = lambda f, g: lambda x: f(g(x))
inc = lambda x: x + 1
doble = lambda x: x * 2
print(componer(inc, doble)(5), componer(doble, inc)(5))
operaciones = {"+": lambda a, b: a + b, "-": lambda a, b: a - b, "*": lambda a, b: a * b}
for simbolo, f in operaciones.items():
    print(6, simbolo, 3, "=", f(6, 3))
def decorar(f):
    def envoltura(x):
        print("antes")
        r = f(x)
        print("después")
        return r
    return envoltura
@decorar
def saludar(n):
    print("hola", n)
    return n * 2
print(saludar("ana"))
def multiplicador(n):
    return lambda x: x * n
triple = multiplicador(3)
print(triple(7), [multiplicador(i)(10) for i in range(3)])
