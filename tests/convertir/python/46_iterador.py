class Cuenta:
    def __init__(self, hasta):
        self.hasta = hasta
        self.actual = 0

    def __iter__(self):
        return self

    def __next__(self):
        if self.actual >= self.hasta:
            raise StopIteration
        self.actual += 1
        return self.actual

for n in Cuenta(3):
    print(n)
suma = 0
for n in Cuenta(5):
    suma += n
print(suma)
