class Animal { static cuenta = 0; #edad = 1; nombre; constructor(nombre) { this.nombre = nombre; Animal.cuenta++; }
  get edad() { return this.#edad; } set edad(e) { if (e < 0) throw new RangeError("edad mala"); this.#edad = e; }
  #privado() { return "p" + this.#edad; } ver() { return this.#privado(); } static crear(...a) { return new this(...a); }
  toString() { return `Animal(${this.nombre})`; } hablar() { return "..."; } }
class Perro extends Animal { constructor(n, raza = "mix") { super(n); this.raza = raza; } hablar() { return super.hablar() + "guau"; } get [Symbol.toStringTag]() { return "Perro"; } }
const p = new Perro("Rex"); p.edad = 5; console.log(`${p}`, p.edad, p.ver(), p.hablar(), Animal.cuenta, p instanceof Animal, p.constructor.name, Perro.crear("Lu").raza);
try { p.edad = -1; } catch (e) { console.log(e instanceof RangeError, e.message, String(e)); }
class ErrorHttp extends Error { constructor(cod, msg) { super(msg); this.name = "ErrorHttp"; this.cod = cod; } get grave() { return this.cod >= 500; } }
try { throw new ErrorHttp(503, "caido"); } catch (e) { console.log(e.name, e.cod, e.message, e.grave, `${e}`, e instanceof ErrorHttp, e instanceof Error); }
function Viejo(x) { if (!(this instanceof Viejo)) return new Viejo(x); this.x = x; } Viejo.prototype.doble = function () { return this.x * 2; }; Viejo.fijo = 7;
console.log(new Viejo(4).doble(), Viejo(5).x, Viejo.fijo);
class Rango { constructor(a, b) { this.a = a; this.b = b; } *[Symbol.iterator]() { for (let i = this.a; i < this.b; i++) yield i; } }
console.log([...new Rango(1, 4)], Math.max(...new Rango(0, 3))); for (const x of new Rango(0, 2)) console.log(x);
const it = { from: 1, to: 3, [Symbol.iterator]() { let c = this.from, t = this.to; return { next: () => c <= t ? { value: c++, done: false } : { value: undefined, done: true } }; } };
console.log([...it], Array.from(it, x => x * 2));
function* fib() { let [a, b] = [0, 1]; while (true) { yield a; [a, b] = [b, a + b]; } }
const g = fib(); console.log(g.next().value, g.next().value, g.next(), [...(function* () { yield* [1, 2]; const r = yield 3; })()]);
for (const x of fib()) { if (x > 20) break; if (x % 2) console.log(x); }
function* eco() { let r = yield "listo"; while (r !== "fin") r = yield r + "!"; return "adios"; } const e = eco(); console.log(e.next().value, e.next("hola").value, e.next("fin"));
const contador = (() => { let c = 0; return { sube: () => ++c, get valor() { return c; } }; })(); contador.sube(); contador.sube(); console.log(contador.valor);
function curry(f) { return function g(...a) { return a.length >= f.length ? f.apply(this, a) : (...b) => g(...a, ...b); }; } console.log(curry((a, b, c) => a + b + c)(1)(2, 3), curry((a, b) => a * b)(4)(5));
const ob = { v: 3, f() { return this.v; } }; const h = ob.f.bind(ob); console.log(h(), ob.f.call(ob), ob.f.apply(ob, []));
function memo(f) { const m = new Map(); return n => m.has(n) ? m.get(n) : (m.set(n, f(n)), m.get(n)); } const ff = memo(n => n < 2 ? n : ff(n - 1) + ff(n - 2)); console.log(ff(50));
function cuenta() { return ++cuenta.n; } cuenta.n = 0; cuenta(); console.log(cuenta(), cuenta.n);
const Ave = class extends Animal { volar() { return this.nombre + " vuela"; } static { this.tipo = "ave"; } }; console.log(new Ave("Pio").volar(), Ave.tipo);
console.log(Object.entries({ a: 1, b: 2 }).map(([k, v]) => k + v), Object.fromEntries([["x", 1]]), Object.assign({}, { a: 1 }, { b: 2 }), Object.freeze([1]).length, structuredClone({ a: [1] }));
const w = new WeakMap(); const kk = {}; w.set(kk, 1); console.log(w.get(kk), new Set([1, 1, 2]).size, [...new Set("aab")], new Map([[1, "a"], ["1", "b"]]).get(1));
