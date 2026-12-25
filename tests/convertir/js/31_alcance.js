let x = 1;
{
  let x = 2;
  console.log("adentro", x);
  { let x = 3; console.log("más adentro", x); }
}
console.log("afuera", x);
const funciones = [];
for (let i = 0; i < 3; i++) funciones.push(() => i * 10);
console.log(funciones.map(f => f()));
function externa() {
  let cuenta = 0;
  function interna() { cuenta++; return cuenta; }
  interna(); interna();
  return cuenta;
}
console.log(externa());
var v = 1;
if (true) { var v = 2; }
console.log(v);
let resultado;
if (v > 1) resultado = "grande"; else resultado = "chico";
console.log(resultado);
let sinValor;
console.log(sinValor, sinValor === undefined);
for (const i of [1, 2]) { const y = i * 2; console.log(y); }
const y = "otra";
console.log(y);
