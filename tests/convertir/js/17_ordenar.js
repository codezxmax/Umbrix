const personas = [
  { nombre: "Ana", edad: 30 },
  { nombre: "Leo", edad: 25 },
  { nombre: "Eva", edad: 30 },
];
const porEdad = [...personas].sort((a, b) => a.edad - b.edad);
console.log(porEdad.map(p => p.nombre));
personas.sort((a, b) => b.edad - a.edad || a.nombre.localeCompare(b.nombre));
console.log(personas);
function burbuja(lista) {
  const xs = [...lista];
  for (let i = 0; i < xs.length; i++) {
    for (let j = 0; j < xs.length - i - 1; j++) {
      if (xs[j] > xs[j + 1]) {
        [xs[j], xs[j + 1]] = [xs[j + 1], xs[j]];
      }
    }
  }
  return xs;
}
console.log(burbuja([64, 34, 25, 12, 22, 11, 90]));
const rapido = xs => {
  if (xs.length <= 1) return xs;
  const [p, ...resto] = xs;
  return [...rapido(resto.filter(x => x < p)), p, ...rapido(resto.filter(x => x >= p))];
};
console.log(rapido([3, 6, 8, 10, 1, 2, 1]));
function buscar(xs, x) {
  let a = 0, b = xs.length - 1;
  while (a <= b) {
    const m = Math.floor((a + b) / 2);
    if (xs[m] === x) return m;
    if (xs[m] < x) a = m + 1; else b = m - 1;
  }
  return -1;
}
console.log(buscar([1, 3, 5, 7, 9], 7), buscar([1, 3], 4));
console.log(["Zeta", "alfa", "Beta"].sort(), ["Zeta", "alfa", "Beta"].sort((a, b) => a.localeCompare(b)));
