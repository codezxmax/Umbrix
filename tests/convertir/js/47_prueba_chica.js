let fallas = 0, pasaron = 0;
function igual(nombre, real, esperado) {
  const a = JSON.stringify(real), b = JSON.stringify(esperado);
  if (a === b) { pasaron++; console.log(`ok ${nombre}`); }
  else { fallas++; console.log(`MAL ${nombre}: ${a} no es ${b}`); }
}
const trozos = (xs, n) => {
  const r = [];
  for (let i = 0; i < xs.length; i += n) r.push(xs.slice(i, i + n));
  return r;
};
const rango = (a, b, paso = 1) => Array.from({ length: Math.ceil((b - a) / paso) }, (_, i) => a + i * paso);
const cremallera = (a, b) => a.map((x, i) => [x, b[i]]);
const debe = (o, ruta) => ruta.split(".").reduce((v, k) => v?.[k], o);
igual("trozos", trozos([1, 2, 3, 4, 5], 2), [[1, 2], [3, 4], [5]]);
igual("rango", rango(0, 10, 3), [0, 3, 6, 9]);
igual("cremallera", cremallera([1, 2], ["a", "b"]), [[1, "a"], [2, "b"]]);
igual("ruta", debe({ a: { b: { c: 5 } } }, "a.b.c"), 5);
igual("ruta que falta", debe({ a: 1 }, "x.y") === undefined, true);
igual("a propósito", 1, 2);
console.log(`${pasaron} de ${pasaron + fallas}`);
