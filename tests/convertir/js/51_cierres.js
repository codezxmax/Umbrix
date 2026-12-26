// Cada vuelta de 'let' tiene su variable; 'var' es de toda la función.
const conLet = [], conVar = [];
for (let i = 0; i < 3; i++) { const doble = i * 2; conLet.push(() => i + doble); }
for (var j = 0; j < 3; j++) conVar.push(() => j);
console.log(conLet.map(f => f()), conVar.map(f => f()));
function crear() {
  const salida = [];
  for (const n of [1, 2]) {
    let total = 0;
    salida.push({ sumar: x => { total += x * n; return total; }, ver: () => total });
  }
  return salida;
}
const [a, b] = crear();
a.sumar(5); b.sumar(5); b.sumar(1);
console.log(a.ver(), b.ver());
let k = 0;
const siguiente = () => k++;
console.log(siguiente(), siguiente(), k, [k++, k++, ++k], k);
const pares = [];
while (k < 9) { const actual = k; k += 2; pares.push(() => actual); }
console.log(pares.map(f => f()));
