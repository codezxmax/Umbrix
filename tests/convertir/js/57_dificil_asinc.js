const espera = (ms, v) => new Promise(r => setTimeout(() => r(v), ms));
async function paso(n) { await espera(1); if (n === 3) throw new Error("tres"); return n * 2; }
async function* gen() { for (let i = 0; i < 3; i++) { await null; yield i; } }
(async () => {
  console.log(await paso(1), await Promise.all([paso(2), 5, espera(2, "x")]));
  try { await paso(3); } catch (e) { console.log("err", e.message); } finally { console.log("listo"); }
  console.log((await Promise.allSettled([paso(1), paso(3)])).map(r => r.status));
  for await (const x of gen()) console.log(x);
  console.log(await Promise.race([espera(50, "lento"), espera(1, "rapido")]), await Promise.any([Promise.reject(new Error("a")), espera(1, "b")]));
  await paso(3).then(() => console.log("no"), e => console.log("rechazo", e.message)).then(() => console.log("sigue"));
  const r = await [1, 2, 3].reduce(async (a, x) => (await a) + x, 0); console.log(r);
})().catch(e => console.log("mal", e)).finally(() => console.log("fin"));
