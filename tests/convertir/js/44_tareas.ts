type Prioridad = "alta" | "media" | "baja";
interface Tarea { id: number; titulo: string; hecha: boolean; prioridad: Prioridad }
class Agenda {
  private tareas: Tarea[] = [];
  private siguiente = 1;
  agregar(titulo: string, prioridad: Prioridad = "media"): Tarea {
    const t: Tarea = { id: this.siguiente++, titulo, hecha: false, prioridad };
    this.tareas.push(t);
    return t;
  }
  completar(id: number): boolean {
    const t = this.tareas.find(x => x.id === id);
    if (!t) return false;
    t.hecha = true;
    return true;
  }
  pendientes(): Tarea[] {
    const peso: Record<Prioridad, number> = { alta: 0, media: 1, baja: 2 };
    return this.tareas.filter(t => !t.hecha).sort((a, b) => peso[a.prioridad] - peso[b.prioridad]);
  }
}
const a = new Agenda();
a.agregar("Barrer", "baja");
a.agregar("Pagar", "alta");
a.agregar("Leer");
console.log(a.completar(3), a.completar(99));
for (const { id, titulo, prioridad } of a.pendientes()) console.log(`#${id} ${titulo} [${prioridad}]`);
console.log(a.pendientes().length);
