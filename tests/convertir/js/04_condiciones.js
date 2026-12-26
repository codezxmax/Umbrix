function clasificar(n) {
  if (n < 0) {
    return "negativo";
  } else if (n === 0) {
    return "cero";
  } else {
    return n % 2 === 0 ? "par" : "impar";
  }
}
for (const n of [-1, 0, 3, 4]) console.log(n, clasificar(n));
const edad = 20, tiene = true;
if (edad >= 18 && tiene) console.log("pasa");
if (!(edad < 18) || !tiene) {
  console.log("pasa también");
}
const vacio = "";
if (vacio) console.log("no"); else console.log("vacío es falso");
if ([]) console.log("una lista vacía es verdadera");
const nada = null;
console.log(nada ?? "por defecto", vacio || "otro", 0 || 5, 0 ?? 5);
console.log(nada === null, nada == undefined, typeof nada, typeof 5, typeof "a");
