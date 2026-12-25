class Cuenta {
  constructor(titular, saldo = 0) {
    this.titular = titular;
    this.saldo = saldo;
    this.movimientos = [];
  }
  depositar(monto) {
    if (monto <= 0) throw new Error("monto inválido");
    this.saldo += monto;
    this.movimientos.push({ tipo: "depósito", monto });
    return this.saldo;
  }
  retirar(monto) {
    if (monto > this.saldo) throw new Error(`saldo insuficiente: ${this.saldo}`);
    this.saldo -= monto;
    this.movimientos.push({ tipo: "retiro", monto });
    return this.saldo;
  }
  resumen() {
    return this.movimientos.map(({ tipo, monto }) => `${tipo}: $${monto}`).join("\n");
  }
}
const c = new Cuenta("Ana", 100);
c.depositar(50);
c.retirar(30);
console.log(c.saldo);
console.log(c.resumen());
try { c.retirar(1000); } catch (e) { console.log(e.message); }
try { c.depositar(-5); } catch (e) { console.log(e.message); }
const totales = c.movimientos.reduce((acc, m) => {
  acc[m.tipo] = (acc[m.tipo] ?? 0) + m.monto;
  return acc;
}, {});
console.log(totales, c);
