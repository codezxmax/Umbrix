const { sumar } = require('./lib/varios');
class Caja {
  constructor(n) { this.n = [n]; }
  poner(x) { this.n.push(x); }
  total() { return this.n.reduce(sumar, 0); }
}
module.exports = Caja;
