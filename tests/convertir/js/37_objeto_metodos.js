const calculadora = {
  valor: 0,
  sumar(n) { this.valor += n; return this; },
  multiplicar(n) { this.valor *= n; return this; },
  get: function () { return this.valor; },
};
console.log(calculadora.sumar(5).multiplicar(3).get());
const modulo = (() => {
  let privado = 0;
  const subir = () => { privado++; };
  return { subir, leer: () => privado };
})();
modulo.subir(); modulo.subir();
console.log(modulo.leer());
const operaciones = {
  "+": (a, b) => a + b,
  "-": (a, b) => a - b,
  "/": (a, b) => a / b,
};
for (const op of Object.keys(operaciones)) console.log(op, operaciones[op](7, 2));
const usar = "+";
if (operaciones[usar]) console.log(operaciones[usar](1, 1));
console.log(operaciones["*"] === undefined, "/" in operaciones);
