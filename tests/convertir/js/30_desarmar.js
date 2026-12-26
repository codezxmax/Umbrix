const config = { servidor: { host: "localhost", puerto: 8080 }, usuarios: ["ana", "leo"] };
const { servidor: { host, puerto }, usuarios: [primero] } = config;
console.log(host, puerto, primero);
function dibujar({ x = 0, y = 0, color = "negro" } = {}) {
  return `${x},${y} ${color}`;
}
console.log(dibujar({ x: 5 }), dibujar(), dibujar({ y: 2, color: "rojo" }));
let a = 1, b = 2;
[a, b] = [b, a];
console.log(a, b);
const { nombre, ...resto } = { nombre: "Ana", edad: 3, pais: "CL" };
console.log(nombre, resto);
const pares = [["x", 1], ["y", 2]];
for (const [k, v] of pares) console.log(k, v);
console.log(pares.map(([k, v]) => `${k}=${v}`).join("&"));
const [, segundo, , cuarto = "nada"] = ["a", "b", "c"];
console.log(segundo, cuarto);
const personas = [{ n: "Ana", d: { c: "Lima" } }];
personas.forEach(({ n, d: { c } }) => console.log(n, c));
