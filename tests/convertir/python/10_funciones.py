def sumar(a, b=10, *otros, factor=1, **extra):
    total = a + b
    for o in otros:
        total += o
    return total * factor

print(sumar(1), sumar(1, 2), sumar(1, 2, 3, 4), sumar(1, 2, factor=3))

def factorial(n):
    """Calcula n!"""
    return 1 if n <= 1 else n * factorial(n - 1)

def fib(n):
    a, b = 0, 1
    for _ in range(n):
        a, b = b, a + b
    return a

print(factorial(5), [fib(i) for i in range(10)])

def aplicar(f, x):
    return f(x)

doble = lambda x: x * 2
print(aplicar(doble, 5), aplicar(lambda t: t + "!", "hola"), aplicar(len, "abc"))

def contador():
    cuenta = 0
    def subir():
        nonlocal cuenta
        cuenta += 1
        return cuenta
    return subir

c = contador()
c()
print(c(), c())

total = 0
def agregar(n):
    global total
    total += n

agregar(5)
agregar(7)
print(total)

def nada():
    pass

print(nada())

def suma(*nums):
    return sum(nums)

print(suma(), suma(1, 2, 3), suma(*[4, 5]))
