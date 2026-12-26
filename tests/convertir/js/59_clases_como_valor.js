const r = /[\ud800-\udbff][\udc00-\udfff]/g; console.log("a🚀b🎉".match(r));
console.log(RegExp("(?:\\ud83c[\\udde6-\\uddff]){2}").test("🇨🇱"), /\ud83d\ude80/.test("🚀"), "🚀x".replace(/[^\ud800-\udfff]/g, "-"));
class P { constructor(x = 1) { this.x = x; } } const hacer = (C, v) => new C(v); console.log(hacer(P, 5).x);
const o = { Clase: P, otra: class Q { constructor(a, b) { this.a = a; this.b = b; } } }; console.log(new o.Clase(7).x, new o.otra(1, 2));
const f = Math["max"]; console.log(f(1, 5), [[1, 2], [3]].map(Object.keys));
