const resultado = [5, 3, 8, 1, 9, 2]
  .filter(n => n > 2)
  .map(n => n * n)
  .sort((a, b) => a - b)
  .slice(0, 3)
  .join(", ");
console.log(resultado);
const ventas = [
  { mes: "ene", monto: 100 }, { mes: "feb", monto: 200 }, { mes: "ene", monto: 50 },
];
const agrupar = (xs, f) => xs.reduce((g, x) => {
  const k = f(x);
  (g[k] = g[k] || []).push(x);
  return g;
}, {});
const grupos = agrupar(ventas, v => v.mes);
console.log(Object.keys(grupos), grupos.ene.length);
console.log(Object.entries(grupos).map(([mes, vs]) => ({ mes, total: vs.reduce((s, v) => s + v.monto, 0) })));
const tuberia = (...fs) => x => fs.reduce((v, f) => f(v), x);
console.log(tuberia(x => x + 1, x => x * 2, String)(5));
const curry = f => a => b => f(a, b);
console.log(curry((a, b) => a - b)(10)(3));
console.log([1, 2, 3, 4].reduce((acc, x) => ({ suma: acc.suma + x, n: acc.n + 1 }), { suma: 0, n: 0 }));
