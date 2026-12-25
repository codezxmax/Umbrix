import { par } from './par.js';
export const impar = n => n === 0 ? false : par(n - 1);
