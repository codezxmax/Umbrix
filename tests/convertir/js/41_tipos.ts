interface Persona {
  nombre: string;
  edad?: number;
  readonly id: number;
}
type Id = string | number;
type Par<T> = [T, T];
const ana: Persona = { nombre: "Ana", id: 1 };
function saludar(p: Persona, veces: number = 1): string {
  return `Hola ${p.nombre}`.repeat(veces);
}
console.log(saludar(ana), saludar(ana, 2), ana.edad);
function primero<T>(xs: T[]): T | undefined {
  return xs[0];
}
console.log(primero<number>([1, 2]), primero(["a"]));
const ids: Id[] = [1, "dos"];
for (const id of ids) {
  if (typeof id === "string") console.log(id.toUpperCase());
  else console.log(id.toFixed(1));
}
const par: Par<number> = [1, 2];
console.log(par[0] + par[1], (ana as any).nombre, ana!.id);
const dic: Record<string, number> = {};
dic["a"] = 1;
dic.b = 2;
console.log(dic, Object.keys(dic).length);
let suma: number = 0;
const numeros: number[] = [1.5, 2, 3];
for (const n of numeros) suma += n;
console.log(suma);
