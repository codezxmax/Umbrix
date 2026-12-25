function dividir(a, b) {
  if (b === 0) throw new Error("no se puede dividir por cero");
  return a / b;
}
try {
  console.log(dividir(6, 3));
  console.log(dividir(1, 0));
} catch (error) {
  console.log("falló:", error.message);
} finally {
  console.log("siempre");
}
class ErrorDeSaldo extends Error {
  constructor(saldo, monto) {
    super(`saldo ${saldo}, pides ${monto}`);
    this.name = "ErrorDeSaldo";
    this.falta = monto - saldo;
  }
}
function sacar(saldo, monto) {
  if (monto > saldo) throw new ErrorDeSaldo(saldo, monto);
  return saldo - monto;
}
try {
  sacar(10, 50);
} catch (e) {
  if (e instanceof ErrorDeSaldo) console.log(e.name, "|", e.message, "|", e.falta);
  else throw e;
}
function intentar(f) {
  try { return f(); } catch { return "nada"; }
}
console.log(intentar(() => JSON.parse("{mal")), intentar(() => 5));
try { null.x; } catch (e) { console.log(e instanceof TypeError, e instanceof Error); }
function conFinal() { try { return "valor"; } finally { console.log("antes de salir"); } }
console.log(conFinal());
try { throw new TypeError("tipo malo"); } catch (e) { console.log(`${e}`); }
