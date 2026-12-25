datos = [12, 15, 12, 18, 20, 15, 12]
n = len(datos)
media = sum(datos) / n
ordenados = sorted(datos)
if n % 2 == 1:
    mediana = ordenados[n // 2]
else:
    mediana = (ordenados[n // 2 - 1] + ordenados[n // 2]) / 2
varianza = sum((x - media) ** 2 for x in datos) / n
desviacion = varianza ** 0.5
moda = max(set(datos), key=datos.count)
print(f"Media: {media:.2f}")
print(f"Mediana: {mediana}")
print(f"Moda: {moda}")
print(f"Desviación: {desviacion:.4f}")
print("Histograma:")
for valor in sorted(set(datos)):
    print(f"{valor:>3} | {'*' * datos.count(valor)}")
acumulado = []
suma = 0
for x in datos:
    suma += x
    acumulado.append(suma)
print(acumulado, media > mediana)
normalizados = [round((x - min(datos)) / (max(datos) - min(datos)), 2) for x in datos]
print(normalizados)
