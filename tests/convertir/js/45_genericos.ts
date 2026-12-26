function agrupar<T, K extends string>(xs: T[], clave: (x: T) => K): Map<K, T[]> {
  const m = new Map<K, T[]>();
  for (const x of xs) {
    const k = clave(x);
    const lista = m.get(k) ?? [];
    lista.push(x);
    m.set(k, lista);
  }
  return m;
}
const m = agrupar(["uno", "dos", "tres", "cuatro"], s => (s.length > 3 ? "largas" : "cortas"));
for (const [k, v] of m) console.log(k, v);
type Resultado<T> = { ok: true; valor: T } | { ok: false; error: string };
function leer(texto: string): Resultado<number> {
  const n = Number(texto);
  return Number.isNaN(n) ? { ok: false, error: `"${texto}" no es un número` } : { ok: true, valor: n };
}
for (const t of ["12", "x"]) {
  const r = leer(t);
  if (r.ok) console.log("valor", r.valor); else console.log("error", r.error);
}
const maximo = <T,>(xs: T[], f: (x: T) => number): T | null => {
  let mejor: T | null = null;
  for (const x of xs) if (mejor === null || f(x) > f(mejor)) mejor = x;
  return mejor;
};
console.log(maximo(["a", "abc", "ab"], s => s.length), maximo([], () => 0));
function esTexto(x: unknown): x is string { return typeof x === "string"; }
console.log([1, "a", null, "b"].filter(esTexto));
