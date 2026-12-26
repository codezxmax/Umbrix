const persona = { nombre: "Ana", edad: 30, "con guion": 1 };
persona.ciudad = "Lima";
persona["pais"] = "Perú";
console.log(persona);
console.log(persona.nombre, persona["edad"], persona.telefono);
console.log(Object.keys(persona), Object.values(persona).length);
delete persona.ciudad;
console.log("ciudad" in persona, "edad" in persona, persona.hasOwnProperty("pais"));
for (const clave in persona) {
  console.log(clave, "=", persona[clave]);
}
for (const [k, v] of Object.entries(persona)) console.log(`${k}: ${v}`);
const copia = { ...persona, edad: 31 };
console.log(copia.edad, persona.edad);
const { nombre, edad, otro = "nada" } = copia;
console.log(nombre, edad, otro);
const clave = "dinamica";
const o = { [clave]: 5, x: { y: { z: 1 } } };
console.log(o, o.x.y.z, o.w?.y, o.x?.y?.z);
console.log(Object.fromEntries([["a", 1], ["b", 2]]), Object.assign({}, { a: 1 }, { b: 2 }));
