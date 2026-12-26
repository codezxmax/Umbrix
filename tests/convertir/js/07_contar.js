const texto = "el gato y el perro y el pez";
const cuentas = {};
for (const palabra of texto.split(" ")) {
  cuentas[palabra] = (cuentas[palabra] || 0) + 1;
}
console.log(cuentas);
const orden = Object.entries(cuentas).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
for (const [palabra, n] of orden) {
  console.log(palabra.padEnd(6), n);
}
const letras = {};
for (const l of "banana") {
  if (!letras[l]) letras[l] = 0;
  letras[l]++;
}
console.log(letras);
const porLargo = {};
texto.split(" ").forEach(p => {
  const n = p.length;
  if (!(n in porLargo)) porLargo[n] = [];
  porLargo[n].push(p);
});
console.log(porLargo);
