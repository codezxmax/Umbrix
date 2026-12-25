export default class Jugador {
  puntos = 0;
  constructor(public nombre: string) {}
  toString() { return `${this.nombre}: ${this.puntos}`; }
}
