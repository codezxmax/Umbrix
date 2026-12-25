const fs = require("fs");
const path = require("path");
const { join } = require("node:path");
const ruta = join("salida_prueba.txt");
fs.writeFileSync(ruta, "uno\ndos\n");
fs.appendFileSync(ruta, "tres\n");
const lineas = fs.readFileSync(ruta, "utf8").split("\n").filter(l => l !== "");
console.log(lineas, fs.existsSync(ruta), fs.existsSync("no_existe.txt"));
console.log(path.basename("/a/b/c.txt"), path.extname("foto.png"), path.dirname("/a/b/c.txt"));
try {
  fs.readFileSync("no_existe.txt", "utf8");
} catch (e) {
  console.log("no está");
}
fs.unlinkSync(ruta);
console.log(fs.existsSync(ruta));
