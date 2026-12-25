class Circulo {
  static creados = 0;
  #secreto = 42;
  constructor(radio) {
    this._radio = radio;
    Circulo.creados++;
  }
  get area() { return Math.PI * this._radio ** 2; }
  get radio() { return this._radio; }
  set radio(valor) {
    if (valor < 0) throw new RangeError("radio negativo");
    this._radio = valor;
  }
  static unitario() { return new Circulo(1); }
  secreto() { return this.#secreto; }
}
const c = new Circulo(2);
console.log(c.area.toFixed(2), c.radio);
c.radio = 3;
console.log(c.radio, c.area.toFixed(3));
try {
  c.radio = -1;
} catch (e) {
  console.log(e.name, e.message);
}
console.log(Circulo.unitario().area.toFixed(1), Circulo.creados, c.secreto());
