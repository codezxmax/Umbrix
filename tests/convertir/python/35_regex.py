import re

texto = "Ana: ana@mail.com, Leo: leo@web.org, tel 555-1234"
print(re.findall(r"\w+@\w+\.\w+", texto))
print(re.findall(r"(\w+)@(\w+)", texto))
m = re.search(r"(\d+)-(\d+)", texto)
if m:
    print(m.group(), m.group(1), m.group(2), m.start())
print(re.sub(r"\d", "#", texto))
print(re.split(r"[,:]\s*", "a: b, c"))
print(bool(re.match(r"^[A-Z]", texto)), re.match("zzz", texto))
print(re.sub(r"(\w+)@", lambda x: x.group(1).upper() + "@", texto))
def valido(correo):
    return re.match(r"^[\w.]+@[\w.]+\.[a-z]{2,}$", correo) is not None
print(valido("a.b@c.cl"), valido("mal@"))
