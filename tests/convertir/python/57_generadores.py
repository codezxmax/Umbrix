import itertools, collections, operator, heapq, bisect, contextlib
def cuenta(n):
    i = 0
    while i < n:
        recibido = yield i
        if recibido: i += recibido
        else: i += 1
g = cuenta(10); print(next(g), g.send(3), next(g), list(g))
def arbol(n):
    if n:
        yield from arbol(n[0])
        yield n[1]
        yield from arbol(n[2])
print(list(arbol(((None, 1, None), 2, (None, 3, None)))))
def pares():
    n = 0
    while True: yield n; n += 2
print(list(itertools.islice(pares(), 5)), list(itertools.takewhile(lambda x: x < 7, pares())))
print([list(v) for k, v in itertools.groupby([1, 1, 2, 3, 3])], list(itertools.product("ab", [1, 2])))
print(list(itertools.combinations([1, 2, 3], 2)), list(itertools.permutations("abc", 2))[:3], list(itertools.accumulate([1, 2, 3], operator.mul)))
print(list(itertools.zip_longest([1, 2], "a", fillvalue="-")), list(itertools.chain.from_iterable([[1], [2, 3]])))
class Cadena:
    def __init__(self, n): self.n = n
    def __iter__(self): self.i = 0; return self
    def __next__(self):
        if self.i >= self.n: raise StopIteration
        self.i += 1; return self.i
print(list(Cadena(3)), sum(Cadena(4)), max(Cadena(5)), 2 in Cadena(3), [*Cadena(2)])
@contextlib.contextmanager
def etiqueta(n):
    print(f"<{n}>")
    try: yield n.upper()
    finally: print(f"</{n}>")
with etiqueta("b") as x: print(x)
h = [5, 1, 4]; heapq.heapify(h); heapq.heappush(h, 0); print(heapq.heappop(h), heapq.nsmallest(2, h), heapq.nlargest(1, h))
l = [1, 3, 5]; bisect.insort(l, 4); print(l, bisect.bisect_left(l, 3))
d = collections.defaultdict(list); d["a"].append(1); print(dict(d), d["b"])
c = collections.Counter("banana"); print(c.most_common(2), c["n"], c - collections.Counter("an"))
q = collections.deque([1, 2, 3], maxlen=3); q.append(4); q.appendleft(0); q.rotate(1); print(q, list(q))
P = collections.namedtuple("P", "x y"); p = P(1, 2); print(p, p.x + p.y, p._replace(x=5), p == (1, 2))
gen = (x * x for x in range(4)); print(next(gen), sum(gen))
it = iter([1, 2, 3]); print(next(it), next(it), next(it, "fin"), next(it, "fin"))
print(dict(zip("abc", itertools.count(1))), list(map(operator.itemgetter(1), [(1, 2), (3, 4)])))
from functools import reduce, partial, lru_cache, total_ordering, singledispatch
print(reduce(operator.add, [1, 2, 3]), partial(pow, 2)(5), partial(int, base=2)("101"))
