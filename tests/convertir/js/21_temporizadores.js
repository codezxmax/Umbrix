console.log("uno");
setTimeout(() => console.log("tres"), 20);
setTimeout(() => console.log("dos y medio"), 5);
console.log("dos");
let veces = 0;
const id = setInterval(() => {
  veces++;
  console.log("vuelta", veces);
  if (veces === 3) clearInterval(id);
}, 30);
Promise.resolve(5).then(x => x * 2).then(x => console.log("promesa", x));
const nunca = setTimeout(() => console.log("nunca"), 10);
clearTimeout(nunca);
