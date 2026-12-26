function dia(n) {
  switch (n) {
    case 1:
      return "lunes";
    case 6:
    case 7:
      return "fin de semana";
    default:
      return "otro";
  }
}
console.log(dia(1), dia(6), dia(7), dia(3));
let salida = "";
for (const op of ["+", "-", "*", "?"]) {
  switch (op) {
    case "+":
      salida += "suma ";
      break;
    case "-": {
      const texto = "resta ";
      salida += texto;
      break;
    }
    case "*":
      salida += "por ";
    // sigue de largo
    default:
      salida += "fin ";
  }
}
console.log(salida);
const nota = 85;
switch (true) {
  case nota >= 90: console.log("A"); break;
  case nota >= 80: console.log("B"); break;
  default: console.log("C");
}
