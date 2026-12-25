function* cuenta(hasta) {
  for (let i = 0; i < hasta; i++) yield i;
}
console.log([...cuenta(5)]);
for (const x of cuenta(3)) console.log(x);
function* aplanar(lista) {
  for (const x of lista) {
    if (Array.isArray(x)) yield* aplanar(x);
    else yield x;
  }
}
console.log(Array.from(aplanar([1, [2, [3, 4]], 5])));
class Rango {
  constructor(a, b) { this.a = a; this.b = b; }
  *[Symbol.iterator]() {
    for (let i = this.a; i <= this.b; i++) yield i;
  }
}
console.log([...new Rango(2, 5)]);
let suma = 0;
for (const n of new Rango(1, 4)) suma += n;
console.log(suma);
