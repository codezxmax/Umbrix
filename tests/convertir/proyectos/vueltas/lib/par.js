import { impar as noPar } from './impar.js';
export function par(n) { return n === 0 ? true : noPar(n - 1); }
export { impar } from './impar.js';
