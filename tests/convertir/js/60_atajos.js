// Los atajos con que escriben las librerías: el objeto global, los prototipos y las funciones con campos.
var raiz = typeof global == "object" && global && global.Object === Object && global;
var protoDeObjeto = Object.prototype, protoDeLista = Array.prototype;
var tiene = protoDeObjeto.hasOwnProperty, comoTexto = protoDeObjeto.toString, corta = protoDeLista.slice;
var maximo = Math.max, redondo = raiz.Math.floor;
console.log(maximo(3, 9, 4), redondo(4.7), tiene.call({ a: 1 }, "a"), comoTexto.call([]), comoTexto.call(null) !== "", corta.call([1, 2, 3], 1));

function sumar() { var total = 0; for (var i = 0; i < arguments.length; i++) total += arguments[i]; return total; }
console.log(sumar(1, 2, 3), sumar.apply(null, [4, 5]), sumar.call(null, 6));

function Pila() { this.datos = []; }
function agregar(x) { this.datos.push(x); return this; }
Pila.prototype.poner = Pila.prototype.sumar = agregar;
Pila.prototype["delete"] = function () { return this.datos.pop(); };
Pila.prototype.cuantos = function () { return this.datos.length; };
var pila = new Pila().poner(1).sumar(2).poner(3);
console.log(pila["delete"](), pila.cuantos());

function memoriza(f) {
  var hecha = function () {
    var clave = arguments[0], guardado = hecha.cache;
    if (guardado.has(clave)) return guardado.get(clave);
    var valor = f.apply(this, arguments);
    guardado.set(clave, valor);
    return valor;
  };
  hecha.cache = new Map();
  return hecha;
}
var veces = 0, doble = memoriza(function (x) { veces++; return x * 2; });
console.log(doble(4), doble(4), veces, doble.cache.size);

function aplica(objeto, metodo) { return objeto[metodo].apply(objeto, corta.call(arguments, 2)); }
console.log(aplica("hola", "slice", 1, 3), aplica([3, 1, 2], "join", "-"), aplica([1, 2, 3], "map", function (x) { return x * x; }));

const elegido = { get mitad() { return this.total / 2; }, set mitad(x) { this.total = x * 2; }, total: 10 };
elegido.mitad = 8; console.log(elegido.total, elegido.mitad, Object.keys(elegido));
externo: for (let i = 0; i < 3; i++) { for (let j = 0; j < 3; j++) { if (j === 2) continue externo; if (i === 2) break externo; console.log(i, j); } }
const objetos = new Map(), uno = {}, otro = {}; objetos.set(uno, "uno").set(otro, "otro"); console.log(objetos.get(uno), objetos.get(otro), uno === otro, uno === uno);
