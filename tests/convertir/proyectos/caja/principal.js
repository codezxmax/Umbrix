const Caja = require('./caja');
const { sumar, NOMBRES, doble } = require('./lib/varios');
const varios = require('./lib/varios.js');
const caja = new Caja(3);
caja.poner(4);
console.log(caja.total(), sumar(1, 2), NOMBRES, varios.triple(2), doble(4));
setTimeout(() => console.log('después'), 5);
console.log('antes');
