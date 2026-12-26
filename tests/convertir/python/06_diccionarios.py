persona = {"nombre": "Ana", "edad": 30}
persona["ciudad"] = "Talca"
print(persona)
print(persona["nombre"], persona.get("edad"), persona.get("pais"), persona.get("pais", "Chile"))
for clave in persona:
    print(clave, "->", persona[clave])
for clave, valor in persona.items():
    print(f"{clave}: {valor}")
print(list(persona.keys()), list(persona.values()), len(persona))
if "edad" in persona:
    persona["edad"] += 1
print(persona["edad"], "x" in persona)
del persona["ciudad"]
print(persona.pop("edad"), persona)
persona.update({"a": 1, "b": 2})
print(persona)
precios = {"pan": 1.5, "leche": 0.99}
total = 0
for p in precios.values():
    total += p
print(round(total, 2))
cuadrados = {n: n * n for n in range(4)}
print(cuadrados, cuadrados[3])
invertido = {v: k for k, v in precios.items()}
print(invertido[1.5])
conteo = {}
for letra in "abracadabra":
    conteo[letra] = conteo.get(letra, 0) + 1
print(conteo)
print(sorted(conteo.items(), key=lambda par: par[1], reverse=True))
grupos = {}
for palabra in ["ala", "ave", "bote", "cama", "casa"]:
    grupos.setdefault(palabra[0], []).append(palabra)
print(grupos)
anidado = {"a": {"b": [1, 2, {"c": 3}]}}
print(anidado["a"]["b"][2]["c"])
