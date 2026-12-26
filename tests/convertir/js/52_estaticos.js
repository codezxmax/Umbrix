const A = 5;
class C { static get ANY() { return A } static x = 3; static f() { return 1 } }
const { ANY, x } = C;
console.log(ANY, x, C.ANY, C.f());
const S = Symbol('uno'), Z = Symbol('uno');
console.log(S === Z, S === S, String(S));
const pide = (a, b) => [a, b];
const elegida = [pide][0];
console.log(elegida(1).length, typeof noExiste, typeof process, [new Uint8Array(3)[1]]);
class Con { constructor(a, b, c = 3) { if (b === undefined) b = 'no'; this.d = [a, b, c].join('-'); } }
console.log(new Con(1).d, new Con(1, 2).d, new Con(1, 2, 4, 5).d);
