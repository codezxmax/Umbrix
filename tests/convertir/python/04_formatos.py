precio = 1234567.891
n = 42
nombre = "Eva"
print(f"{precio:,.2f} {precio:.0f} {precio:12.1f}|")
print(f"{n:05d} {n:>6} {n:<6}| {n:^6}| {n:x} {n:b} {n:o} {n:+d}")
print(f"{nombre:>10}|{nombre:<10}|{nombre:^10}|{nombre:*^9}|")
print(f"{0.256:.1%} {1/3:.3f} {2/3!r:.5}")
ancho = 8
print(f"{nombre:{ancho}}|{n:>{ancho}}|")
print(f"{n=} {nombre!r} {[1, 2.0]}")
print(f"{{llaves}} {n * 2} {'si' if n > 40 else 'no'} {nombre.upper()}")
print(f"{12345.678:e} {0.00001234} {1e20} {123456789012345678}")
tabla = [("pan", 1.5, 3), ("leche", 0.99, 12)]
for producto, valor, cantidad in tabla:
    print(f"{producto:<8}{valor:>6.2f}{cantidad:>4}")
