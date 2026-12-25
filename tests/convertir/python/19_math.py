import math
from math import sqrt, pi

print(sqrt(16), math.floor(3.7), math.ceil(3.2), math.factorial(5))
print(round(pi, 4), round(math.e, 3), math.gcd(12, 18), math.pow(2, 3))
print(round(math.sin(0.5), 6), round(math.log(10), 6), math.log10(1000), math.log2(8))
print(math.hypot(3, 4), math.trunc(-2.7), math.inf > 5, math.fabs(-3))
def distancia(x1, y1, x2, y2):
    return math.sqrt((x2 - x1) ** 2 + (y2 - y1) ** 2)
print(distancia(0, 0, 3, 4))
print(round(math.degrees(math.pi), 3), round(math.radians(180), 5))
