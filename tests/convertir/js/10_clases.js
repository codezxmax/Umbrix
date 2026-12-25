class Animal {
  constructor(nombre, sonido = "...") {
    this.nombre = nombre;
    this.sonido = sonido;
  }
  hablar() {
    return `${this.nombre} dice ${this.sonido}`;
  }
  toString() {
    return `Animal(${this.nombre})`;
  }
}
class Perro extends Animal {
  constructor(nombre) {
    super(nombre, "guau");
    this.trucos = [];
  }
  aprender(truco) {
    this.trucos.push(truco);
    return this;
  }
  hablar() {
    return super.hablar() + "!";
  }
}
const gato = new Animal("Michi", "miau");
const perro = new Perro("Toby");
perro.aprender("sentarse").aprender("rodar");
console.log(gato.hablar(), perro.hablar());
console.log(perro.trucos, `${gato}`, String(perro));
console.log(perro instanceof Animal, gato instanceof Perro);
for (const a of [gato, perro]) console.log(a.hablar());
console.log(gato);
