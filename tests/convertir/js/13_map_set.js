const precios = new Map([["pan", 100], ["leche", 80]]);
precios.set("queso", 300).set("pan", 120);
console.log(precios.get("pan"), precios.get("vino"), precios.has("leche"), precios.size);
for (const [producto, precio] of precios) console.log(producto, precio);
precios.delete("leche");
console.log([...precios.keys()], [...precios.values()], precios);
precios.forEach((v, k) => console.log(k + "=" + v));
const vistos = new Set();
for (const x of [1, 2, 2, 3, 1]) {
  if (vistos.has(x)) console.log("repetido", x);
  vistos.add(x);
}
console.log(vistos.size, [...vistos], vistos);
console.log([...new Set("abracadabra")].sort().join(""));
const a = new Set([1, 2, 3]), b = new Set([2, 3, 4]);
console.log([...a].filter(x => b.has(x)), new Set([...a, ...b]).size);
const porEdad = new Map();
for (const p of [{ n: "Ana", e: 30 }, { n: "Leo", e: 25 }, { n: "Eva", e: 30 }]) {
  if (!porEdad.has(p.e)) porEdad.set(p.e, []);
  porEdad.get(p.e).push(p.n);
}
console.log(porEdad);
