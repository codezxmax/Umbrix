const inventario = [
  { id: 1, nombre: "Lápiz", precio: 150.5, stock: 10, etiquetas: ["escuela"] },
  { id: 2, nombre: "Cuaderno", precio: 1200, stock: 0, etiquetas: ["escuela", "papel"] },
  { id: 3, nombre: "Goma", precio: 90, stock: 25, etiquetas: [] },
];
const total = inventario.reduce((s, p) => s + p.precio * p.stock, 0);
console.log("Total:", total, total.toFixed(2));
const disponibles = inventario.filter(p => p.stock > 0).map(p => p.nombre);
console.log(disponibles);
const agotado = inventario.find(p => p.stock === 0);
console.log(agotado ? agotado.nombre : "ninguno", inventario.find(p => p.id === 99));
const conDescuento = inventario.map(p => ({ ...p, precio: p.precio * 0.9 }));
console.log(conDescuento.map(p => p.precio.toFixed(1)));
const porId = Object.fromEntries(inventario.map(p => [p.id, p.nombre]));
console.log(porId);
for (const { nombre, precio, stock } of inventario) {
  console.log(`${nombre.padEnd(10)}|${String(precio).padStart(8)}|${stock > 0 ? "sí" : "no"}`);
}
const etiquetas = [...new Set(inventario.flatMap(p => p.etiquetas))];
console.log(etiquetas, inventario);
