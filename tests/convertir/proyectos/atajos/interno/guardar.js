// Lo usa Bodega como un método: su 'this' es la bodega.
function guardar(clave, valor) {
  this.total += this.tiene(clave) ? 0 : 1;
  this.datos[clave] = valor;
  return this;
}
module.exports = guardar;
