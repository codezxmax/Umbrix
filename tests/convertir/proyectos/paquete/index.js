// Junta todo lo del paquete.
const suma = require('./lib/suma');
const Punto = require('./clases/punto');
const crear = () => new Punto();
module.exports = { suma, Punto, VERSION: '2.0', opciones: { patron: new RegExp('ab', suma(0, 1) ? 'i' : undefined) }, crear };
