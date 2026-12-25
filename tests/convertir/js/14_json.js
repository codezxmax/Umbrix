const datos = { nombre: "Ana", notas: [5, 6.5, 7], activo: true, nada: null, dir: { calle: "Uno" } };
const texto = JSON.stringify(datos);
console.log(texto);
console.log(JSON.stringify(datos, null, 2));
const vuelta = JSON.parse(texto);
console.log(vuelta.notas[1], vuelta.dir.calle, vuelta.nada === null);
vuelta.notas.push(1);
console.log(vuelta.notas.length, datos.notas.length);
const copia = JSON.parse(JSON.stringify(datos));
copia.dir.calle = "Dos";
console.log(datos.dir.calle, copia.dir.calle);
try {
  JSON.parse("{ mal json");
} catch (e) {
  console.log("json malo", e.name);
}
console.log(JSON.stringify([1, "a", [], {}]), JSON.stringify("con \"comillas\""));
