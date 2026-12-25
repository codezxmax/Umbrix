export const TAMANO = 3;
export interface Celda { fila: number; columna: number }
const total = 'otro';
export default class Tablero {
  private celdas: string[][] = [];
  marcas = 0;
  constructor(readonly lado: number) {
    for (let i = 0; i < lado; i++) this.celdas.push(Array(lado).fill('.'));
  }
  marcar({ fila, columna }: Celda, quien: string): number {
    if (this.celdas[fila][columna] !== '.') return 0;
    this.celdas[fila][columna] = quien[0];
    this.marcas += 1;
    return total.length;
  }
  texto(): string { return this.celdas.map(f => f.join('')).join('\n'); }
}
