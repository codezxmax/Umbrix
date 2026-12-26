const t = "La lluvia en Sevilla 2024-05-06"; const re = /(?<a>\d{4})-(?<m>\d\d)-(?<d>\d\d)/u;
const m = t.match(re); console.log(m[0], m.index, m.groups.a, m.groups.m, re.test(t), t.search(/en/));
console.log(t.replace(re, "$<d>/$<m>/$<a>"), t.replace(/(\w+) (\w+)/, "$2 $1"), t.replace(/l/gi, (x, i) => i), [...t.matchAll(/l+/gi)].map(x => x.index), t.match(/[aeiou]/g).length);
const g = /a(\d)/g; let r; while ((r = g.exec("a1 a2 b a3")) !== null) console.log(r[1], g.lastIndex);
console.log("1234567.891".replace(/\B(?=(\d{3})+(?!\d))/g, ","), "camelCaseTexto".replace(/([A-Z])/g, "_$1").toLowerCase(), "a_b_c".replace(/_(\w)/g, (_, c) => c.toUpperCase()));
console.log("x".codePointAt(0), String.fromCharCode(72, 105), "ñandú".normalize("NFD").replace(/[\u0300-\u036f]/g, ""), "€".length, [..."🚀a"].length, encodeURIComponent("a b&c=ñ"), decodeURIComponent("a%20b"), escape ? "ok" : "");
console.log("b,a;c".split(/[,;]/), "a1b2".split(/\d/), "abc".split(""), "abc".substring(2, 0), "abc".slice(-2), "abc".substr(1, 1), "abcabc".lastIndexOf("b"), "a".localeCompare("b"), "a" < "b", "Z" < "a");
console.log(JSON.stringify({ a: [1, null, undefined, NaN], c: "x\"y", d: new Date(0), e: { toJSON() { return 5; } } }), JSON.stringify([1, { a: 2 }], null, 2), JSON.parse('{"a":[1,2]}', (k, v) => typeof v === "number" ? v + 1 : v));
const tag = (s, ...v) => s.raw.join("|") + v.join(","); console.log(tag`a${1}b${2}c`, String.raw`\n${1}`, `línea
dos`);
console.log([1, 2, 3].toString(), String([1, [2, 3]]), String({}), [] + [], [] + {}, [1] == 1, "1" == 1, null == undefined, null === undefined, NaN === NaN, Object.is(NaN, NaN), [null, undefined, 1].join("-"));
console.log(parseInt("101", 2), (5).toString(2).padStart(8, "0"), Number.MAX_SAFE_INTEGER, Number.isInteger(5.0), (25).toString(36), 0.1 * 3, 1e-7, 123456789012345680000, -0, [-0], 100, 1.0, 5e-324, 0xff, 0b11, 0o17, 1_000);
const d = new Date(Date.UTC(2024, 1, 29, 12, 30)); console.log(d.toISOString(), d.getUTCDay(), d.getTime(), new Date("2024-03-01T00:00:00Z") - d);
console.log([5, 1, 4].toSorted?.(), [1, 2, 3].fill(0, 1), [1, 2, 3, 4].splice(1, 2), Array.isArray([]), Array.of(7), new Array(3).fill().map((_, i) => i), [3, 2, 1].reverse(), [1, 2].concat(3, [4, [5]]), [1, 2, 3].indexOf(4), [[1, 2], [3]].flatMap(x => x), ["b", "a"].entries().next().value);
console.log(typeof Symbol("x"), Symbol("d").description);
console.log("%s tiene %d años", "Ana", 30, "extra"); console.log("%o", 5); console.log({ f() {} }, new Error("z").message);
