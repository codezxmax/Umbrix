var guardar = require('./interno/guardar'), Symbol = require('./interno/simbolo');
var tieneSuyo = Object.prototype.hasOwnProperty;
var etiqueta = Symbol ? Symbol.toStringTag : undefined;

function Bodega(entradas) {
  var i = -1, largo = entradas == null ? 0 : entradas.length;
  this.datos = Object.create(null);
  this.total = 0;
  while (++i < largo) this.poner(entradas[i][0], entradas[i][1]);
}

Bodega.prototype.tiene = function (clave) { return tieneSuyo.call(this.datos, clave); };
Bodega.prototype.poner = Bodega.prototype.guardar = guardar;
Bodega.prototype['delete'] = function (clave) {
  var estaba = this.tiene(clave) && delete this.datos[clave];
  this.total -= estaba ? 1 : 0;
  return estaba;
};
Bodega.conEtiqueta = etiqueta !== undefined;
module.exports = Bodega;
