// Los grupos de una expresión regular que no participaron son undefined.
const V = /^(\d+)\.(\d+)(?:-([a-z]+))?$/;
for (const t of ['1.2-beta', '1.2', 'x']) {
  const m = t.match(V);
  if (m) console.log(m[1], m[2], m[3], m[3] ? 'con' : 'sin');
  else console.log('no');
}
const [, dia, hora] = '25 10:30'.match(/(\d+) ([\d:]+)/);
console.log(dia + '/' + hora);
console.log('a1b-'.replace(/([a-z])(\d)?/g, (todo, letra, n) => n ? letra + n : `${letra}?`));
const otra = new RegExp('(a)|(b)');
const r = otra.exec('b');
console.log(r[0], r[1], r[2], r.index);
function digitoEn(texto, i) { return esDigito(texto[i]); }
function esDigito(c) { return c !== undefined && c >= '0' && c <= '9'; }
console.log(digitoEn('a1', 1), digitoEn('a1', 2), digitoEn('a1', 0));
class Ficha {
  constructor(x) {
    if (x instanceof Ficha) return x;
    this.x = x;
  }
}
const f1 = new Ficha(1);
console.log(new Ficha(f1).x, new Ficha(2).x);
function primeroDistinto(a, b) {
  let i = 0;
  do {
    const x = a[i];
    const y = b[i];
    if (x === undefined && y === undefined) return -1;
    if (x !== y) return i;
  } while (++i);
}
console.log(primeroDistinto([1, 2], [1, 3]), primeroDistinto([1], [1]), primeroDistinto([1], [1, 5]));
const envuelve = marca => ($0, a, b) => `${marca}${b}${a}${marca}`;
console.log('ab-cd'.replace(/(\w)(\w)/g, envuelve('*')), 'xyz'.replace(/y/, () => 'Y'));
console.log(/^[\x41-\x43]\u00f1$/.test('Bñ'), /^[\x41-\x43]$/.test('D'), 'a.b'.split(/\x2e/));
