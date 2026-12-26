var Bodega = require('./bodega');
var maximo = require('./interno/raiz').Math.max;

var frutas = new Bodega([['pera', 3], ['uva', 20]]);
frutas.poner('kiwi', 7).guardar('uva', 25);
console.log(frutas.total, frutas.datos.uva, frutas.tiene('kiwi'), frutas.tiene('toString'));
console.log(frutas['delete']('pera'), frutas['delete']('pera'), frutas.total, Bodega.conEtiqueta);
console.log(maximo(2, 8, 5), new Bodega().total);
