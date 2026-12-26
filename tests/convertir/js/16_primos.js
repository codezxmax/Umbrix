function criba(limite) {
  const es = new Array(limite + 1).fill(true);
  es[0] = es[1] = false;
  for (let i = 2; i * i <= limite; i++) {
    if (es[i]) {
      for (let j = i * i; j <= limite; j += i) es[j] = false;
    }
  }
  return es.reduce((lista, v, i) => (v ? [...lista, i] : lista), []);
}
console.log(criba(50));
const esPrimo = n => {
  for (let d = 2; d <= Math.sqrt(n); d++) if (n % d === 0) return false;
  return n > 1;
};
console.log([1, 2, 9, 97, 100].map(esPrimo));
function mcd(a, b) { while (b) { [a, b] = [b, a % b]; } return a; }
console.log(mcd(48, 18), mcd(7, 5));
const fib = [0, 1];
while (fib.length < 15) fib.push(fib[fib.length - 1] + fib[fib.length - 2]);
console.log(fib.join(" "));
