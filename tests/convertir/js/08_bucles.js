for (let i = 0; i < 3; i++) console.log(i);
for (let i = 10; i > 0; i -= 3) console.log("baja", i);
for (let i = 1; i <= 10; i += 4) console.log("sube", i);
let n = 5;
while (n > 0) {
  n--;
  if (n === 3) continue;
  if (n === 1) break;
  console.log("n", n);
}
let k = 0;
do {
  k += 2;
} while (k < 7);
console.log(k);
for (let i = 0, j = 10; i < j; i++, j -= 2) console.log(i, j);
const xs = [1, 2, 3, 4, 5];
for (let i = 0; i < xs.length; i++) {
  if (xs[i] % 2 === 0) continue;
  console.log(xs[i]);
}
for (let i = 0; i < 20; i++) {
  if (i * i > 50) { console.log("salió en", i); break; }
  if (i % 2) i++;
}
for (let f = 1; f <= 3; f++) {
  let fila = "";
  for (let c = 1; c <= 3; c++) fila += f * c + " ";
  console.log(fila.trim());
}
