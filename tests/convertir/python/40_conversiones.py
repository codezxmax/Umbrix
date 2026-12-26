def a_binario(n):
    if n == 0:
        return "0"
    bits = ""
    while n > 0:
        bits = str(n % 2) + bits
        n = n // 2
    return bits

print(a_binario(10), bin(10), int("1010", 2), hex(255), int("ff", 16), oct(8))
def romano(n):
    valores = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1]
    simbolos = ["M", "CM", "D", "CD", "C", "XC", "L", "XL", "X", "IX", "V", "IV", "I"]
    r = ""
    for v, s in zip(valores, simbolos):
        while n >= v:
            r += s
            n -= v
    return r
print(romano(1994), romano(2024))
celsius = [0, 25, 100]
print([c * 9 / 5 + 32 for c in celsius])
print({c: round(c * 1.8 + 32, 1) for c in celsius})
print(str(3.0), str(True), int(True), float(5), list("abc"), tuple([1, 2]))
print(type(1).__name__, type("a").__name__, type([]).__name__, type(1.5).__name__, type(None).__name__)
segundos = 3725
print(f"{segundos // 3600:02d}:{segundos % 3600 // 60:02d}:{segundos % 60:02d}")
