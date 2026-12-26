from itertools import permutations, combinations, product, accumulate, chain

print(list(combinations([1, 2, 3], 2)))
print(["".join(p) for p in permutations("abc")])
print(list(product([1, 2], ["a", "b"])))
print(list(accumulate([1, 2, 3, 4])))
print(list(chain([1, 2], [3], [4, 5])))
print(len(list(combinations(range(6), 3))))
