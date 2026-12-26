import io, os, re, sys, json, tempfile, struct
from pathlib import Path
base = Path("zz_prueba") / "sub"
base.mkdir(parents=True, exist_ok=True)
f = base / "uno.txt"
f.write_text("hola\nmundo\n")
print(f.as_posix(), f.name, f.stem, f.suffix, f.parent.as_posix(), f.exists(), f.is_file(), base.is_dir(), f.read_text().split())
(base / "dos.md").write_text("x"); (base / "b.txt").touch()
print(sorted(p.name for p in base.iterdir()), sorted(p.name for p in base.glob("*.txt")), len(list(Path("zz_prueba").rglob("*.txt"))))
print(f.with_suffix(".bak").as_posix(), f.parts, f.relative_to("zz_prueba").as_posix(), f.parent.parent == Path("zz_prueba"), str(f).endswith("uno.txt"))
with f.open() as h:
    for n, linea in enumerate(h, 1): print(n, linea.rstrip())
with open(f, "a") as h: h.write("fin\n")
with open(f) as a, open(base / "copia.txt", "w") as b:
    for l in a: b.write(l.upper())
print((base / "copia.txt").read_text())
with open(base / "d.bin", "wb") as h:
    h.write(struct.pack("<IH", 7, 9)); h.write(b"\x00\xff")
with open(base / "d.bin", "rb") as h:
    a, b = struct.unpack("<IH", h.read(6)); print(a, b, h.read(1), h.read(), h.read())
s = io.StringIO(); s.write("a,b\n"); print("c", 1, file=s); print(repr(s.getvalue()))
r = io.StringIO("x\ny\nz"); print(r.readline(), r.read(), [l for l in io.StringIO("1\n2\n")])
b = io.BytesIO(b"abcdef"); b.seek(2); print(b.read(2), b.tell(), b.getvalue())
class Medidor:
    def __init__(self, n): self.n = n
    def __enter__(self): print("abre", self.n); return self
    def __exit__(self, *args): print("cierra", self.n, args[0] is None); return False
def usa(n):
    with Medidor(n) as m, Medidor(n + 1) as k:
        if n == 1: return m.n + k.n
        for i in range(3):
            with Medidor(10 + i):
                if i == 1: break
    return "fin"
print(usa(1), usa(2))
try:
    with Medidor(5): raise KeyError("z")
except KeyError as e:
    e = str(e) + "!"; print(e)
TOK = re.compile(r"\s*(?:(\d+)|(.))").match
i = 0; salida = []
while i < len("12 + 3"):
    m = TOK("12 + 3", i); salida.append(m.group(1) or m.group(2)); i = m.end()
print(salida)
def dibuja(x: "int | str"):
    return isinstance(x, int | str), isinstance(x, (list, tuple))
print(dibuja(3), dibuja([1]))
for p in sorted(Path("zz_prueba").rglob("*"), reverse=True): p.unlink() if p.is_file() else p.rmdir()
os.rmdir("zz_prueba"); print(os.path.exists("zz_prueba"))
print("%-5s|%5.1f|%03d|%s" % ("ab", 2.345, 7, [1, 2]), "{0}-{0}-{1:>4}".format("x", 5), f"{'x':-^9}{3.14159:.3f}{1234567:,}{255:08b}{'a'!r}")
d = json.loads('{"a": [1, {"b": null}], "c": true}'); print(d["a"][1]["b"], json.dumps(d), json.dumps([1.5, "ñ"], ensure_ascii=False))
print(sys.version_info >= (3, 8), sys.platform != "zz")
