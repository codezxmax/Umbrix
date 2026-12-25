const texto = `Había una vez un barco.
El barco era azul; el mar, también.`;
const palabras = texto.toLowerCase().replace(/[.,;]/g, "").split(/\s+/);
console.log(palabras.length, palabras);
const unicas = new Set(palabras);
console.log(unicas.size);
const larga = palabras.reduce((a, b) => (b.length > a.length ? b : a), "");
console.log(larga);
const vocales = [...texto.toLowerCase()].filter(l => "aeiouáéíóú".includes(l)).length;
console.log(vocales, texto.split("\n").length);
const esPalindromo = t => {
  const limpio = t.toLowerCase().replace(/[^a-z]/g, "");
  return limpio === [...limpio].reverse().join("");
};
console.log(esPalindromo("Anita lava la tina"), esPalindromo("hola"));
const cesar = (t, k) => t.split("").map(c => {
  if (!/[a-z]/i.test(c)) return c;
  const base = c === c.toUpperCase() ? 65 : 97;
  return String.fromCharCode((c.charCodeAt(0) - base + k + 26) % 26 + base);
}).join("");
console.log(cesar("Hola Mundo", 3), cesar(cesar("Hola Mundo", 3), -3));
