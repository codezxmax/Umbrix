function pedir(ok) {
  return new Promise((resolver, rechazar) => {
    if (ok) resolver("datos");
    else rechazar(new Error("sin conexión"));
  });
}
async function probar() {
  console.log(await pedir(true));
  const r = await pedir(false).catch(e => "rescatado: " + e.message);
  console.log(r);
  const [a, b] = await Promise.all([pedir(true), 5]);
  console.log(a, b);
  let intentos = 0;
  const conReintentos = async (f, n) => {
    for (let i = 1; i <= n; i++) {
      try { return await f(); } catch (e) { console.log("intento", i, e.message); }
    }
    throw new Error("se acabaron");
  };
  const v = await conReintentos(async () => {
    intentos += 1;
    if (intentos < 3) throw new Error("todavía no");
    return intentos;
  }, 5);
  console.log("salió", v);
}
probar();
