class Punto {
  constructor(x, y) {
    if (x === undefined) x = 'nada';
    this.x = x;
    this.y = y;
  }
  toString() { return `(${this.x}, ${this.y})`; }
}
module.exports = Punto;
