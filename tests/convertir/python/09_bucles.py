for i in range(3):
    print(i, end=" ")
print()
for i in range(2, 10, 3):
    print(i, end=",")
print()
for i in range(5, 0, -1):
    print(i, end=" ")
print("¡ya!")
n = 0
while n < 10:
    n += 1
    if n == 3:
        continue
    if n == 6:
        break
    print(n)
for n in range(2, 12):
    for d in range(2, n):
        if n % d == 0:
            break
    else:
        print(n, "es primo")
while True:
    n -= 1
    if n < 5:
        break
print("n vale", n)
for i, c in enumerate(["a", "b"], start=1):
    print(i, c)
for a, b in zip([1, 2], [3, 4]):
    print(a * b)
total = 0
for fila in range(1, 4):
    for columna in range(1, 4):
        total += fila * columna
print(total, fila, columna)
for x in reversed([1, 2, 3]):
    print(x)
i = 10
while i > 0:
    i -= 4
else:
    print("terminó", i)
