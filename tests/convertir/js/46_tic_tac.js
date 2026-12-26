const lineas = [[0, 1, 2], [3, 4, 5], [6, 7, 8], [0, 3, 6], [1, 4, 7], [2, 5, 8], [0, 4, 8], [2, 4, 6]];
function ganador(t) {
  for (const [a, b, c] of lineas) {
    if (t[a] && t[a] === t[b] && t[a] === t[c]) return t[a];
  }
  return t.every(Boolean) ? "empate" : null;
}
let tablero = Array(9).fill(null);
let turno = "X";
for (const jugada of [4, 0, 2, 6, 3, 5, 1, 7, 8]) {
  if (tablero[jugada] !== null) continue;
  tablero = tablero.map((v, i) => (i === jugada ? turno : v));
  const g = ganador(tablero);
  if (g) {
    console.log(g === "empate" ? "Empate" : `Gana ${g}`);
    break;
  }
  turno = turno === "X" ? "O" : "X";
}
for (let f = 0; f < 3; f++) console.log(tablero.slice(f * 3, f * 3 + 3).map(x => x ?? "-").join("|"));
