const m = [[1, 2], [3, 4]], n = [[5, 6], [7, 8]];
function multiplicar(a, b) {
  const r = [];
  for (let i = 0; i < a.length; i++) {
    r[i] = [];
    for (let j = 0; j < b[0].length; j++) {
      let suma = 0;
      for (let k = 0; k < b.length; k++) suma += a[i][k] * b[k][j];
      r[i][j] = suma;
    }
  }
  return r;
}
console.log(multiplicar(m, n));
const transponer = a => a[0].map((_, i) => a.map(fila => fila[i]));
console.log(transponer([[1, 2, 3], [4, 5, 6]]));
const tablero = Array.from({ length: 3 }, () => Array(3).fill("."));
tablero[1][1] = "X";
tablero[0][2] = "O";
console.log(tablero.map(f => f.join(" ")).join("\n"));
console.log(m.flat().reduce((a, b) => a + b), Math.max(...m.flat()));
