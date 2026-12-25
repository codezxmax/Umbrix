exports = module.exports = {};
const re = exports.re = [];
const src = exports.fuentes = ['a'];
exports.contar = function (texto) {
  const cuenta = {};
  for (const letra of texto) {
    if (!cuenta[String(letra)]) cuenta[String(letra)] = 0;
    cuenta[String(letra)] += 1;
  }
  return cuenta;
};
re.push(...exports.fuentes, 'b');
exports.entorno = typeof process === 'object' && process.env && process.env.NO_ESTA_ESTO ? 'sí' : 'no';
