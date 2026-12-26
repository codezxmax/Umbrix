// etiquetas, coma, switch raro, do/while, var levantado
externo: for (let i = 0; i < 4; i++) {
  for (let j = 0; j < 4; j++) {
    if (j === 2) continue externo;
    if (i === 2) break externo;
    console.log(i, j);
  }
}
bloque: { console.log("a"); if (1 < 2) break bloque; console.log("no"); }
let n = 0; buscar: while (true) { do { n++; if (n > 5) break buscar; } while (n % 2); console.log("n", n); }
function tipo(x) { switch (typeof x) { case "number": case "bigint": return "num"; case "string": { const l = x.length; return "txt" + l; } default: return "otro"; } }
console.log(tipo(1), tipo("ab"), tipo(null), tipo(undefined));
function cae(x) { const r = []; switch (x) { case 1: r.push("uno"); case 2: r.push("dos"); break; default: r.push("def"); case 3: r.push("tres"); } return r.join(); }
console.log(cae(1), cae(2), cae(3), cae(9));
console.log(sube(3)); function sube(x) { return x + 1; }
var v = 1; { var v = 2; } console.log(v);
for (var k = 0, m = 10; k < m; k++, m--) ; console.log(k, m);
const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i * 10); console.log(fs.map(f => f()));
const o = { a: 1, get doble() { return this.a * 2; }, set doble(x) { this.a = x / 2; }, ["c" + 1]: 3, m() { return this.a; } };
o.doble = 10; console.log(o.a, o.doble, o.c1, o.m(), "a" in o, delete o.c1, o.c1, Object.keys(o));
const { a: aa, z = 5, ...resto } = { a: 1, b: 2, c: 3 }; console.log(aa, z, resto);
const [p, , q = 7, ...r] = [1, 2, undefined, 4, 5]; console.log(p, q, r);
let x1 = 1, y1 = 2; [x1, y1] = [y1, x1]; console.log(x1, y1);
console.log([..."hola"].reverse().join(""), Math.max(...[1, 5, 3]), [1, [2, [3, [4]]]].flat(Infinity), Array.from({ length: 3 }, (_, i) => i * i));
console.log(null ?? "d", 0 || "x", 0 ?? "x", o?.b?.c, o.nada?.(), (1, 2), void 0, !!"", +"5", -"3", "5" * "2", "5" + 2, 5 + +"2");
let c = 0; c ||= 5; c &&= 6; let u; u ??= 3; console.log(c, u, 2 ** 10, 7 % -3, -7 % 3, 5 / 2 | 0, ~~-3.7, 1 << 4, -1 >>> 28, 5 & 3, 5 ^ 1);
try { null.x; } catch ({ name, message }) { console.log(name); } finally { console.log("fin"); }
try { throw { cod: 5 }; } catch (e) { console.log(e.cod); }
function f(a, b = a + 1, ...c) { return [a, b, c, arguments.length]; } console.log(f(1), f(1, 2, 3, 4));
console.log(((a, b) => a + b).length, f.name, (function () { return typeof this; })() !== "x");
console.log([3, 1, 2].sort(), [10, 9, 1].sort(), [10, 9, 1].sort((a, b) => a - b), [1, 2, 3].includes(2), [1, 2, 3].at(-1), [1, 2, 3, 4].findLast(x => x % 2), "a-b-c".split("-", 2));
console.log(`${1 + 1} ${[1, 2]} ${{}} ${null}`, "abc".replace(/b/g, m => m.toUpperCase()), "aXbX".replaceAll("X", "-"), "x".padStart(3, "ab"), "abc".at(-1), "a,b".split(","), "  t ".trim());
if (true) function dentro() { return "si"; }
console.log(typeof dentro, isNaN("x"), parseInt("12px"), parseFloat("1.5e3x"), Number(""), Number("0x1f"), (255).toString(16), (1234.5678).toFixed(2), (0.1 + 0.2).toFixed(10), 1e21, 1 / 3);
