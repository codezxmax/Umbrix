const esperar = ms => new Promise(resolve => setTimeout(resolve, ms));
async function buscar(id) {
  await esperar(5);
  if (id < 0) throw new Error("id malo");
  return { id, nombre: "usuario" + id };
}
async function principal() {
  const u = await buscar(1);
  console.log(u.nombre);
  try {
    await buscar(-1);
  } catch (e) {
    console.log("falló:", e.message);
  }
  const varios = await Promise.all([1, 2, 3].map(buscar));
  console.log(varios.map(v => v.id));
  for (const id of [7, 8]) {
    const { nombre } = await buscar(id);
    console.log(nombre);
  }
  return "listo";
}
principal().then(r => console.log(r)).catch(e => console.log("mal", e)).finally(() => console.log("fin"));
