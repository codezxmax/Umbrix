a = {1, 2, 3}
b = set([3, 4])
a.add(5)
a.add(1)
print(len(a), 5 in a, 9 in a)
print(sorted(a | b), sorted(a & b), sorted(a - b), sorted(a ^ b))
a.discard(100)
a.remove(1)
print(sorted(a), a == {5, 3, 2}, {2}.issubset(a))
vistos = set()
unicos = []
for n in [1, 2, 1, 3, 2]:
    if n not in vistos:
        vistos.add(n)
        unicos.append(n)
print(unicos, len(set("mississippi")), set())
