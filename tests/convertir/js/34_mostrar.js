console.log([1, "dos", true, null, [3], { a: 1 }]);
console.log({ a: { b: { c: { d: 1 } } }, lista: [[1, [2, [3]]]] });
console.log([], {}, [[]], [{}], { a: [] });
console.log("%s tiene %d años y %i%%", "Ana", 30.5, 99.9);
console.log("a", 1, [2], { b: "x" });
console.log([1.5, -0, 0, 1e21, 1e-7, 123456789.123]);
console.log(["uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho"]);
console.log(Array.from({ length: 30 }, (_, i) => i));
console.log([{ id: 1, nombre: "primero", activo: true }, { id: 2, nombre: "segundo", activo: false }]);
console.log({ texto: "it's", otro: 'di "hola"', salto: "a\nb" });
console.log(new Map([["a", { x: 1 }]]), new Set(["a", "b"]), [new Set()]);
class Punto { constructor(x, y) { this.x = x; this.y = y; } }
console.log(new Punto(1, 2), [new Punto(3, 4)]);
console.log([function () {}, () => 1].length, [true, false, true]);
