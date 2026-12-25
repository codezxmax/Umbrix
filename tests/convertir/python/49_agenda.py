import json

class Contacto:
    def __init__(self, nombre, telefono, correo=None):
        self.nombre = nombre
        self.telefono = telefono
        self.correo = correo

    def a_dict(self):
        return {"nombre": self.nombre, "telefono": self.telefono, "correo": self.correo}

class Agenda:
    def __init__(self):
        self.contactos = {}

    def agregar(self, contacto):
        if contacto.nombre in self.contactos:
            print(f"{contacto.nombre} ya existe")
            return
        self.contactos[contacto.nombre] = contacto

    def buscar(self, texto):
        return [c for c in self.contactos.values() if texto.lower() in c.nombre.lower()]

    def exportar(self):
        return json.dumps([c.a_dict() for c in self.contactos.values()], ensure_ascii=False)

agenda = Agenda()
agenda.agregar(Contacto("Ana Pérez", "555-1", "ana@x.cl"))
agenda.agregar(Contacto("Luis Soto", "555-2"))
agenda.agregar(Contacto("Ana Pérez", "555-3"))
for c in agenda.buscar("ana"):
    print(c.nombre, c.telefono, c.correo or "sin correo")
print(agenda.exportar())
print(len(agenda.contactos), "Luis Soto" in agenda.contactos)
