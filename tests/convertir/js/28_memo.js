const memo = {};
function fib(n) {
  if (n in memo) return memo[n];
  if (n < 2) return n;
  memo[n] = fib(n - 1) + fib(n - 2);
  return memo[n];
}
console.log(fib(50));
function memorizar(f) {
  const cache = new Map();
  return x => {
    if (cache.has(x)) return cache.get(x);
    const r = f(x);
    cache.set(x, r);
    return r;
  };
}
let llamadas = 0;
const cuadrado = memorizar(x => { llamadas++; return x * x; });
console.log(cuadrado(4), cuadrado(4), cuadrado(5), llamadas);
function hanoi(n, a, b, c, pasos = []) {
  if (n === 0) return pasos;
  hanoi(n - 1, a, c, b, pasos);
  pasos.push(`${a}->${c}`);
  return hanoi(n - 1, b, a, c, pasos);
}
console.log(hanoi(3, "A", "B", "C").length, hanoi(2, "A", "B", "C"));
const permutar = xs => xs.length <= 1 ? [xs] : xs.flatMap((x, i) => permutar([...xs.slice(0, i), ...xs.slice(i + 1)]).map(p => [x, ...p]));
console.log(permutar([1, 2, 3]).map(p => p.join("")).join(" "));
