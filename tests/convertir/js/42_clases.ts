abstract class Figura {
  protected nombre: string;
  constructor(nombre: string) { this.nombre = nombre; }
  abstract area(): number;
  describir(): string { return `${this.nombre}: ${this.area().toFixed(2)}`; }
}
class Cuadrado extends Figura {
  private readonly lado: number;
  constructor(lado: number) { super("Cuadrado"); this.lado = lado; }
  area(): number { return this.lado ** 2; }
}
class Circulo extends Figura {
  constructor(public radio: number) { super("Círculo"); }
  area() { return Math.PI * this.radio * this.radio; }
}
const figuras: Figura[] = [new Cuadrado(3), new Circulo(1.5)];
figuras.forEach(f => console.log(f.describir()));
interface Forma { area(): number }
const total = (fs: Forma[]): number => fs.reduce((s, f) => s + f.area(), 0);
console.log(total(figuras).toFixed(3));
class Caja<T> {
  private cosas: T[] = [];
  agregar(x: T): this { this.cosas.push(x); return this; }
  get cuantas(): number { return this.cosas.length; }
  sacar(): T | undefined { return this.cosas.pop(); }
}
const caja = new Caja<string>();
caja.agregar("a").agregar("b");
console.log(caja.cuantas, caja.sacar(), caja.cuantas);
