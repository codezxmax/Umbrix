"use strict";
const notas = { Ana: [6, 5.5, 7], Leo: [4, 3.9], Eva: [] };
const promedio = xs => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : 0);
for (const [nombre, ns] of Object.entries(notas)) {
  const p = promedio(ns);
  console.log(`${nombre}: ${p.toFixed(2)} ${p >= 4 ? "aprueba" : "reprueba"}`);
}
const mejor = Object.keys(notas).reduce((a, b) => (promedio(notas[a]) >= promedio(notas[b]) ? a : b));
console.log("Mejor:", mejor);
const romano = n => {
  const tabla = [[1000, "M"], [900, "CM"], [500, "D"], [400, "CD"], [100, "C"], [90, "XC"], [50, "L"], [40, "XL"], [10, "X"], [9, "IX"], [5, "V"], [4, "IV"], [1, "I"]];
  let r = "";
  for (const [v, s] of tabla) while (n >= v) { r += s; n -= v; }
  return r;
};
console.log(romano(1994), romano(2024), romano(9));
const binario = n => n === 0 ? "" : binario(Math.floor(n / 2)) + (n % 2);
console.log(binario(10), binario(255));
const fizz = n => n % 15 === 0 ? "FizzBuzz" : n % 5 === 0 ? "Buzz" : n % 3 === 0 ? "Fizz" : n;
console.log(Array.from({ length: 15 }, (_, i) => fizz(i + 1)).join(" "));
