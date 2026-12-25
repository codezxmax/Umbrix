;(function (nombre, raiz, fabrica) {
  if (typeof exports === 'object') { module.exports = fabrica() }
  else if (typeof define === 'function' && define.amd) { define(fabrica) }
  else { raiz[nombre] = fabrica() }
}('envuelto', this, function () {
  const tabla = { a: 1 };
  function buscar(x, si_no) { return tabla[x] || si_no; }
  return buscar;
}))
