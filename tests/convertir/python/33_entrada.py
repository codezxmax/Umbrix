nombre = input("¿Cómo te llamas? ")
edad = int(input("¿Edad? "))
print(f"Hola {nombre}, en 10 años tendrás {edad + 10}")
total = 0
while True:
    linea = input("> ")
    if linea == "fin":
        break
    try:
        total += float(linea)
    except ValueError:
        print("No es un número")
print("Total:", total)
