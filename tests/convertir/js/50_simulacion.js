class Azar {
  constructor(semilla) { this.s = semilla; }
  siguiente() { this.s = (this.s * 16807) % 2147483647; return this.s; }
  entre(a, b) { return a + (this.siguiente() % (b - a + 1)); }
}
const azar = new Azar(42);
const dados = Array.from({ length: 10 }, () => azar.entre(1, 6));
console.log(dados);
const mazo = ["oro", "copa"].flatMap(p => [1, 2, 3].map(n => `${n} de ${p}`));
for (let i = mazo.length - 1; i > 0; i--) {
  const j = azar.siguiente() % (i + 1);
  [mazo[i], mazo[j]] = [mazo[j], mazo[i]];
}
console.log(mazo);
let vida = ["..#..", "..#..", "..#.."].map(f => [...f].map(c => c === "#"));
function paso(m) {
  return m.map((fila, f) => fila.map((viva, c) => {
    let n = 0;
    for (let df = -1; df <= 1; df++) for (let dc = -1; dc <= 1; dc++) {
      if ((df || dc) && m[f + df]?.[c + dc]) n++;
    }
    return n === 3 || (viva && n === 2);
  }));
}
vida = paso(vida);
console.log(vida.map(f => f.map(c => (c ? "#" : ".")).join("")).join("\n"));
