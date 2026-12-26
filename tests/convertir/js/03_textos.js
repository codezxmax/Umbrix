const t = "  Hola, Mundo  ";
console.log(t.trim(), "|", t.trimStart(), "|", t.trimEnd() + "|");
const s = "el perro de san roque";
console.log(s.split(" "), s.split(" ").length);
console.log(s.indexOf("perro"), s.indexOf("gato"), s.includes("san"), s.startsWith("el"), s.endsWith("x"));
console.log(s.slice(3, 8), s.slice(-5), s.substring(8, 3), s[0], s.charAt(100) === "");
console.log(s.replace("r", "R"), s.replaceAll("r", "R"));
console.log("ab".repeat(3), "7".padStart(3, "0"), "x".padEnd(4, ".") + "|");
console.log("a-b-c".split("-").join("+"), "abc".split("").reverse().join(""));
console.log("abc" < "abd", "Z" < "a", "a".charCodeAt(0), String.fromCharCode(72, 105));
console.log(s.split(" ").map(p => p[0].toUpperCase() + p.slice(1)).join(" "));
console.log("línea1\nlínea2\ttab \\ fin");
console.log(`varias
líneas`);
console.log("a,b,,c".split(","), "".split(",").length);
