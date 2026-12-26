let estado = 1;
let cuantos = 0;
export function semilla(n: number): void { estado = n; }
export const entero = (hasta: number): number => {
  estado = (estado * 16807) % 2147483647;
  cuantos++;
  return estado % hasta;
};
export function usos() { return cuantos; }
