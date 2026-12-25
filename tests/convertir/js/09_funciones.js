function sumar(a, b = 10) {
  return a + b;
}
const doble = x => x * 2;
const potencia = (base, exp = 2) => {
  let r = 1;
  for (let i = 0; i < exp; i++) r *= base;
  return r;
};
function total(...numeros) {
  return numeros.reduce((s, n) => s + n, 0);
}
function aplicar(f, x) { return f(x); }
const componer = (f, g) => x => f(g(x));
console.log(sumar(1), sumar(1, 2), doble(4), potencia(3), potencia(2, 5));
console.log(total(1, 2, 3), total(), total(...[4, 5]));
console.log(aplicar(doble, 5), componer(doble, doble)(3));
function contador() {
  let n = 0;
  return { sumar: () => ++n, ver: () => n };
}
const c = contador();
c.sumar(); c.sumar();
console.log(c.ver());
function factorial(n) { return n <= 1 ? 1 : n * factorial(n - 1); }
console.log(factorial(10));
console.log(saludo("Eva"));
function saludo(nombre, tratamiento) {
  return tratamiento ? `${tratamiento} ${nombre}` : `Hola ${nombre}`;
}
console.log(saludo("Eva", "Dra."));
(function () { console.log("de inmediato"); })();
