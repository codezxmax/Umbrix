enum Color { Rojo, Verde = 5, Azul }
enum Estado { Activo = "ACTIVO", Inactivo = "INACTIVO" }
console.log(Color.Rojo, Color.Verde, Color.Azul, Estado.Activo);
function describir(e: Estado): string {
  switch (e) {
    case Estado.Activo: return "anda";
    case Estado.Inactivo: return "no anda";
  }
}
console.log(describir(Estado.Activo), describir(Estado.Inactivo));
type Forma = { tipo: "circulo"; radio: number } | { tipo: "rect"; ancho: number; alto: number };
const area = (f: Forma): number => {
  switch (f.tipo) {
    case "circulo": return 3 * f.radio * f.radio;
    case "rect": return f.ancho * f.alto;
  }
};
const formas: Forma[] = [{ tipo: "circulo", radio: 2 }, { tipo: "rect", ancho: 3, alto: 4 }];
console.log(formas.map(area));
const c: Color = Color.Azul;
if (c === Color.Azul) console.log("azul");
