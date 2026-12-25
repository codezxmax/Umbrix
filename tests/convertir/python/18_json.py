import json

datos = {"nombre": "Ñandú", "edad": 5, "notas": [1, 2.5, None, True], "vacio": {}}
texto = json.dumps(datos)
print(texto)
print(json.dumps(datos, ensure_ascii=False, indent=2))
leido = json.loads(texto)
print(leido["nombre"], leido["notas"][1], len(leido))
print(json.loads('{"a": [1, 2, {"b": false}]}')["a"][2]["b"])
print(json.dumps([1, "dos"]), json.dumps({"b": 1, "a": 2}, sort_keys=True))
with open("datos_convertir.json", "w") as f:
    json.dump(datos, f)
with open("datos_convertir.json") as f:
    otra = json.load(f)
print(otra == datos)
import os
os.remove("datos_convertir.json")
try:
    json.loads("{mal")
except json.JSONDecodeError:
    print("json malo")
