from dataclasses import dataclass, field, asdict, replace
from enum import Enum, IntEnum, auto
from typing import *
from math import *
import re, json, textwrap, string, random, copy
@dataclass(order=True, frozen=True)
class V:
    x: int
    y: int = 0
print(V(1) < V(1, 2), V(1, 2) == V(1, 2), asdict(V(3)), replace(V(1), y=9), hash(V(1)) == hash(V(1)), {V(1), V(1)})
class Color(Enum):
    ROJO = 1
    VERDE = auto()
    @property
    def corto(self): return self.name[0]
    @classmethod
    def defecto(cls): return cls.VERDE
print(Color.ROJO, Color.VERDE.value, Color(1), Color["VERDE"], [c.name for c in Color], Color.ROJO.corto, Color.defecto() is Color.VERDE)
class N(IntEnum): A = 1; B = 2
print(N.A + 1, N.B > N.A)
print(floor(2.7), sqrt(16), gcd(12, 18), factorial(5), pi > 3, inf > 10, hypot(3, 4))
m = re.match(r"(?P<a>\d+)-(?P<b>\w+)", "12-ab z"); print(m.group("a"), m.groups(), m.groupdict(), m.span(), m[2])
print(re.sub(r"(\w)(\d)", r"\2\1", "a1 b2"), re.sub(r"\d+", lambda m: str(int(m.group()) * 2), "a1b22"), re.split(r"[,;]\s*", "a, b;c"))
print(re.findall(r"(\w)=(\d)", "a=1 b=2"), re.findall(r"(?<!\w)ab(?=c)", "abc xabc ab"), bool(re.fullmatch(r"(a|b)*\1", "abb")), re.sub(r"(?i)HOLA", "x", "Hola hola"))
print(re.sub(r"(?<=\d)(?=(\d{3})+$)", ",", "1234567"), [x.start() for x in re.finditer("a", "banana")], re.escape("a.b"))
s = "Hola {} y {n:>5} {0!r}".format("Ana", n=3) if False else "Hola {} y {n:>5}".format("Ana", n=3); print(s, "%s-%05.2f-%x" % ("a", 3.14159, 255), f"{'a':*^7}|{12345.678:,.1f}|{5:+d}|{0.5:%}|{255:#x}|{1e10:g}")
print(textwrap.dedent("""
    a
      b
    """).strip(), string.ascii_lowercase[:5], "a-b_c".translate(str.maketrans("-_", "  ")), "ß".upper(), "x".zfill(3), "aXb".swapcase(), "a b".title())
a, (b, *c), d = 1, (2, 3, 4), 5; print(a, b, c, d)
x = y = [1]; x.append(2); print(y, x is y, copy.deepcopy({"a": [1]}), [1, 2][::-1], (1, 2) + (3,), [0] * 3)
if (n := len("hola")) > 3: print(n)
print([i for i in range(20) if i % 3 == 0 if i % 2 == 0], {k: v for k, v in zip("ab", range(2))}, {c for c in "aab"} == {"a", "b"}, [[j for j in range(i)] for i in range(3)])
print(json.dumps({"b": [1, 2.0, None, True], "a": "ñ"}, sort_keys=True, ensure_ascii=False, indent=2), json.loads('{"a": 1e3}'))
match {"tipo": "c", "r": 2, "xs": [1, 2, 3]}:
    case {"tipo": "c", "r": int(r), "xs": [p, *q]} if r > 1: print("círculo", r, p, q)
    case _: print("?")
print(divmod(-7, 2), -7 // 2, -7 % 3, 7 % -3, round(2.5), round(-0.55, 1), 2 ** -1, 0.1 + 0.2, 1e100, 5 // 2.0, abs(-3), int(-3.7), bin(10), hex(255), oct(8), 0b11, 0xFF, 1_000)
print(sorted({"b": 1, "a": 2}.items(), key=lambda kv: -kv[1]), min([3, 1], key=lambda v: -v), any(x > 2 for x in [1, 3]), all([]), max("a", "b"), sorted("bca", reverse=True), list(reversed([1, 2])), sum([[1], [2]], []))
print({**{"a": 1}, "b": 2} | {"c": 3}, {1, 2} & {2, 3}, {1} | {2}, {1, 2} - {1}, {1, 2} ^ {2, 3}, frozenset([1]) <= {1, 2}, {1: "a"}.setdefault(1, "z"), "a" "b", not [], None or "x", 0 and 1, 1 < 2 < 3, 5 if [] else 6)
global_ = 1
def f():
    global global_; global_ += 1
    def h(): nonlocal_ = 1; return nonlocal_
    return h() + global_
print(f(), global_, __name__)
for i in range(3):
    if i == 5: break
else: print("sin break")
while True:
    try: raise StopIteration
    except StopIteration: break
print("a\tb\\n", r"\d", """x"y""", 'it\'s', "\u00f1", "\N{BULLET}" if True else "", len("🚀"), "abc"[-2:], "a,b,,".split(","), " a  b ".split(), "abcabc".rfind("b"), "abc".index("c"), "a.b.c".rsplit(".", 1), "a=b=c".partition("="), "x".join(map(str, [1, 2])), "abc".isalpha(), "12".isdigit(), "Hola".center(8, "."))
del d
print("d" in dir() if False else "ok")
