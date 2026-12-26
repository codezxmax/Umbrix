def http(codigo):
    match codigo:
        case 200:
            return "ok"
        case 301 | 302:
            return "movido"
        case c if c >= 500:
            return "servidor"
        case _:
            return "otro"

print(http(200), http(302), http(503), http(404))

def orden(texto):
    match texto.split():
        case ["ir", lugar]:
            return "vas a " + lugar
        case ["tomar", *cosas]:
            return f"tomas {len(cosas)}"
        case []:
            return "nada"
        case _:
            return "no entiendo"

print(orden("ir norte"), orden("tomar a b c"), orden(""), orden("x y z"))
