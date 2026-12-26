// Un juego en varios archivos.
import Tablero, { TAMANO as lado, type Celda } from './tablero.js';
import * as azar from './util/azar';
import { Jugador, sumar } from './util';
import { basename } from 'node:path';

const total = lado * lado;
const t: Tablero = new Tablero(lado);
const jugadores: Jugador[] = [new Jugador('Ana'), new Jugador('Beto')];
let turno = 0;
azar.semilla(7);
while (turno < 4) {
  const j = jugadores[turno % jugadores.length];
  const celda: Celda = { fila: azar.entero(lado), columna: azar.entero(lado) };
  j.puntos = sumar(j.puntos, t.marcar(celda, j.nombre));
  turno++;
}
console.log(t.texto());
console.log(jugadores.map(j => `${j}`).join(', '), total, basename('/x/y.ts'));
console.log(t.marcas, azar.usos());
