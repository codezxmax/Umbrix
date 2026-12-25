a = 17
b = 5
print(a + b, a - b, a * b, a / b, a // b, a % b, a ** b)
print(-a // b, -a % b, a // -b, a % -b)
print(10 / 2, 7.0, 1e3, 0.1 + 0.2)
print(round(2.5), round(3.5), round(2.675, 2), round(1234.5678, 1))
print(abs(-3), abs(-2.5), max(3, 9, 2), min(4, 1.5))
print(int("42") + 1, float("2.5") * 2, int(3.99), int(-3.99))
print(divmod(17, 5), pow(2, 10))
x = 10
x += 5
x -= 3
x *= 2
x //= 5
x **= 3
x %= 7
print(x)
y = 9
y /= 2
print(y)
print(0xFF, 0b101, 0o17, 1_000_000)
print(5 == 5.0, 3 != 4, 1 < 2 < 3, not True)
print(7 & 3, 7 | 8, 6 ^ 3, ~5, 1 << 4, 100 >> 2)
