"""Lo que un programa de Umbrix usa y Python no trae, o hace de otra manera."""

import atexit
import base64
import copy
import csv
import dataclasses
import functools
import hashlib
import hmac
import http.server
import inspect
import io
import json
import math
import mimetypes
import os
import platform
import random
import re
import secrets
import shutil
import sqlite3
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
import webbrowser
import zlib
from datetime import datetime, timedelta, timezone
from decimal import Decimal
from enum import Enum


class _SinDar:
    """Lo que vale un argumento que nadie dio, cuando None es una respuesta posible."""


SIN_DAR = _SinDar()


class Celda:
    """Una variable que cada vuelta de un bucle tiene por separado."""

    __slots__ = ("valor",)

    def __init__(self, valor):
        self.valor = valor


class Comparable:
    """Compara con '<' y '>' según lo que dé el método 'comparar'."""

    def _orden(self, otro):
        comparar = getattr(self, "comparar", None) or self.compare
        return comparar(otro)

    def __lt__(self, otro):
        return self._orden(otro) < 0

    def __le__(self, otro):
        return self._orden(otro) <= 0

    def __gt__(self, otro):
        return self._orden(otro) > 0

    def __ge__(self, otro):
        return self._orden(otro) >= 0


class Recorrible:
    """Se recorre con lo que dan sus métodos 'proximo' ([valor], o []) o 'siguiente' (hasta None)."""

    def __iter__(self):
        proximo = getattr(self, "proximo", None) or getattr(self, "try_next", None)
        if proximo:
            while dado := proximo():
                yield dado[0]
            return
        yield from iter(getattr(self, "siguiente", None) or self.next, None)


# Las palabras de Python que un campo no puede tener como nombre llevan '_' al final.
def _campos(valor):
    return {(k[:-1] if k.endswith("_") and k[:-1] in _PALABRAS else k): v for k, v in vars(valor).items()}


_PALABRAS = frozenset(__import__("keyword").kwlist)


def _es_forma(valor):
    return dataclasses.is_dataclass(valor) and not isinstance(valor, type)


def _nombres(valor):
    """El de su estructura, o el de sus opciones y el de la opción."""
    return type(valor).__qualname__.split("<locals>.")[-1].split(".")


def tipo_de(valor):
    if valor is None:
        return "void"
    if isinstance(valor, bool):
        return "bool"
    for clase, nombre in ((int, "int"), (float, "float"), (str, "text"), (list, "list"), (dict, "map")):
        if isinstance(valor, clase):
            return nombre
    if isinstance(valor, (bytes, bytearray)):
        return "bytes"
    if isinstance(valor, Tarea):
        return "tarea"
    if _es_forma(valor):
        return _nombres(valor)[0]
    if isinstance(valor, Enum):
        return type(valor).__name__
    return "act" if callable(valor) else "map"


def _texto_decimal(valor):
    if math.isnan(valor):
        return "NaN"
    if math.isinf(valor):
        return "inf" if valor > 0 else "-inf"
    escrito = repr(valor)
    if "e" in escrito:
        escrito = format(Decimal(escrito), "f")
    return escrito.removesuffix(".0")


def texto(valor, _dentro=()):
    """Un valor como lo muestra Umbrix: 'true', 'nulo', '[1, 2]', 'Punto { x: 1 }'."""
    if isinstance(valor, str):
        return valor.value if isinstance(valor, Enum) else valor
    if valor is None:
        return "nulo"
    if isinstance(valor, bool):
        return "true" if valor else "false"
    if isinstance(valor, float):
        return _texto_decimal(valor)
    if isinstance(valor, int):
        return str(valor)
    if isinstance(valor, Enum):
        return valor.value
    if isinstance(valor, (bytes, bytearray)):
        inicio = " ".join(f"{b:02x}" for b in valor[:16])
        return f"<bytes {len(valor)}{': ' if valor else ''}{inicio}{' ...' if len(valor) > 16 else ''}>"
    es_forma = _es_forma(valor)
    if not es_forma and (not isinstance(valor, (list, tuple, set, dict)) or hasattr(valor, "_fields")):
        if isinstance(valor, Tarea):
            return "<tarea>"
        if callable(valor) and hasattr(valor, "__name__"):
            return f"<act {valor.__name__}>"
        return str(valor)
    if any(valor is otro for otro in _dentro) or len(_dentro) >= 500:
        return "..."
    if es_forma and type(valor).__str__ is not object.__str__:
        return str(valor)
    dentro = (*_dentro, valor)
    if es_forma and len(_nombres(valor)) > 1:
        datos = ", ".join(f"{k}: {texto(v, dentro)}" for k, v in _campos(valor).items())
        return _nombres(valor)[-1] + (f"({datos})" if datos else "")
    if es_forma or isinstance(valor, dict):
        campos = _campos(valor) if es_forma else valor
        pares = ", ".join(f"{k}: {texto(v, dentro)}" for k, v in campos.items())
        return f"{_nombres(valor)[0] + ' ' if es_forma else ''}{{ {pares} }}"
    return "[" + ", ".join(texto(v, dentro) for v in valor) + "]"


def decir(*valores):
    print(*(texto(v) for v in valores))


def imprimir(*valores):
    print(*(texto(v) for v in valores), end="")


def leer_linea(mensaje=""):
    """Lo que escriba la persona, o un texto vacío si no hay más."""
    try:
        return input(texto(mensaje))
    except EOFError:
        return ""


# ---------- Errores ----------


def fallar(motivo):
    raise RuntimeError(texto(motivo))


def no_disponible(nombre):
    raise RuntimeError(f"'{nombre}' no está disponible en Python")


def mensaje(error):
    """El motivo de un error, con las palabras de Umbrix."""
    dicho = str(error)
    if isinstance(error, ZeroDivisionError):
        return "Módulo por cero" if "modulo" in dicho else "División por cero"
    if isinstance(error, RecursionError):
        return "Recursión demasiado profunda"
    if isinstance(error, IndexError):
        if dicho.startswith("pop from"):
            return "No se puede hacer pop() en una lista vacía"
        return dicho if dicho.startswith("Índice") else "Índice fuera de rango"
    if isinstance(error, KeyError):
        return f"Clave '{error.args[0] if error.args else ''}' no encontrada en el mapa"
    if isinstance(error, ValueError):
        entero = re.match(r"invalid literal for int\(\) with base 10: (.*)$", dicho, re.S)
        decimal = re.match(r"could not convert string to float: (.*)$", dicho, re.S)
        if entero or decimal:
            valor = (entero or decimal)[1][1:-1]
            return f"No se puede convertir '{valor}' a {'int' if entero else 'float'}"
        faltan = re.match(r"not enough values to unpack \(expected (?:at least )?(\d+), got (\d+)\)", dicho)
        if faltan:
            return f"La lista tiene {faltan[2]} elemento(s) y se necesitan {faltan[1]}"
        if dicho.startswith("byte must be in range"):
            return "Un byte va de 0 a 255"
    return dicho


def intentar(hacer):
    try:
        return {"ok": True, "valor": hacer(), "error": ""}
    except Exception as error:
        return {"ok": False, "valor": None, "error": mensaje(error)}


def o_si_falla(intento, respaldo=None, *, luego=None):
    """Lo que dé el intento, o el respaldo si falla o da None."""
    try:
        valor = intento()
    except Exception:
        valor = None
    if valor is not None:
        return valor
    return respaldo if luego is None else luego()


def valor_o(mapa, clave, respaldo):
    """El valor de una clave, o el respaldo si falta o es None."""
    valor = mapa.get(clave)
    return respaldo if valor is None else valor


# ---------- Números ----------


def dividir(a, b):
    """La división de Umbrix: la de dos enteros es un entero, sin la parte que sobra."""
    if isinstance(a, int) and isinstance(b, int):
        cociente = abs(a) // abs(b)
        return cociente if (a < 0) == (b < 0) else -cociente
    return a / b


def resto(a, b):
    """El resto de 'dividir', con el signo del primer número."""
    if isinstance(a, int) and isinstance(b, int):
        sobra = abs(a) % abs(b)
        return -sobra if a < 0 else sobra
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        if b == 0:
            raise ZeroDivisionError("modulo")
        return math.fmod(a, b)
    return a % b


def sumar(valores):
    total = 0
    for i, valor in enumerate(valores):
        total = valor if i == 0 and _es_forma(valor) else total + valor
    return total


def rango(desde, hasta, paso=1, con_el_final=False):
    if paso == 0:
        raise RuntimeError("El paso de un rango no puede ser 0")
    return range(desde, hasta + (1 if paso > 0 else -1) if con_el_final else hasta, paso)


def arco(nombre, x):
    """asin o acos, que fuera de -1 a 1 no dan un número."""
    return getattr(math, nombre)(x) if -1 <= x <= 1 else math.nan


def math_round(numero, decimales=None):
    """Redondea la mitad hacia afuera: 2.5 es 3."""
    if isinstance(numero, int):
        return numero if decimales is None else float(numero)

    def mitad(n):
        entero = math.trunc(n)
        return entero + (1 if n > 0 else -1) if abs(n - entero) >= 0.5 else entero

    if decimales is None:
        return mitad(numero)
    escala = 10.0 ** min(15, max(0, decimales))
    try:
        return mitad(numero * escala) / escala
    except (OverflowError, ValueError):
        # No es un número, o es infinito.
        return numero


def math_sqrt(numero):
    return math.sqrt(numero) if numero >= 0 else math.nan


def math_log(numero, base=None):
    if numero <= 0:
        return -math.inf if numero == 0 else math.nan
    return math.log(numero) if base is None else math.log(numero) / math.log(base)


def bits_izquierda(numero, cuantos):
    if not 0 <= cuantos < 64:
        raise RuntimeError(f"Se mueven entre 0 y 63 bits, no {cuantos}")
    movido = (numero << cuantos) & 0xFFFF_FFFF_FFFF_FFFF
    return movido - (1 << 64) if movido >> 63 else movido


def formatear(valor, formato):
    """Los formatos de '{x:.2}' que Python no tiene, como 'miles'."""
    partes = re.fullmatch(r"([<>^]?)(\d*)(miles)?(?:\.(\d+))?([%xb]?)", formato)
    if not partes or not formato:
        raise RuntimeError(f"Formato desconocido '{formato}'")
    lado, ancho, miles, decimales, estilo = partes.groups()
    es_numero = isinstance(valor, (int, float)) and not isinstance(valor, bool)

    def rellenar(escrito, a_la_derecha):
        falta = int(ancho or 0) - len(escrito)
        if falta <= 0:
            return escrito
        if len(ancho) > 1 and ancho[0] == "0":
            return "-" + "0" * falta + escrito[1:] if escrito.startswith("-") else "0" * falta + escrito
        antes = falta // 2 if lado == "^" else falta if lado == ">" or (lado == "" and a_la_derecha) else 0
        return " " * antes + escrito + " " * (falta - antes)

    if not es_numero:
        propio = getattr(valor, "con_formato", None) or getattr(valor, "to_format", None)
        return texto(propio(formato)) if propio else rellenar(texto(valor), False)
    if isinstance(valor, int) and estilo in ("x", "b"):
        return rellenar(format(valor & 0xFFFF_FFFF_FFFF_FFFF, estilo), True)
    numero = valor * 100.0 if estilo == "%" else valor
    if isinstance(numero, int):
        escrito = str(numero) + ("." + "0" * int(decimales) if int(decimales or 0) else "")
    elif not math.isfinite(numero):
        escrito = _texto_decimal(numero)
    elif decimales is not None:
        escrito = f"{numero:.{decimales}f}"
    else:
        escrito = re.sub(r"\.?0+$", "", f"{numero:.10f}") if estilo == "%" else _texto_decimal(numero)
    if miles and not re.search("[a-zA-Z]", escrito):
        signo, entero, fraccion = re.fullmatch(r"(-?)(\d+)(?:\.(\d+))?", escrito).groups()
        escrito = signo + f"{int(entero):,}".replace(",", ".") + (f",{fraccion}" if fraccion else "")
    return rellenar(escrito + ("%" if estilo == "%" else ""), True)


# ---------- Listas, mapas y estructuras ----------


def elemento(valores, indice):
    """Un elemento por su posición. A diferencia de Python, una negativa es un error."""
    if isinstance(indice, int) and not isinstance(valores, dict):
        if not 0 <= indice < len(valores):
            raise IndexError(f"Índice {indice} fuera de rango (longitud {len(valores)})")
        return valores[indice]
    if _es_forma(valores):
        return campo(valores, indice)
    return como_mapa(valores)[indice] if isinstance(valores, type) else valores[indice]


def poner(valores, indice, valor):
    if isinstance(indice, int) and not isinstance(valores, dict) and not 0 <= indice < len(valores):
        raise IndexError(f"Índice {indice} fuera de rango (longitud {len(valores)})")
    if _es_forma(valores):
        poner_campo(valores, indice, valor)
    else:
        valores[indice] = valor


def _de_python(nombre):
    return nombre + "_" if nombre in _PALABRAS else nombre


def campo(dueno, nombre):
    """El campo de un mapa, de una estructura o de cualquier objeto."""
    if isinstance(dueno, dict):
        if nombre not in dueno:
            raise RuntimeError(f"El mapa no contiene la clave '{nombre}'")
        return dueno[nombre]
    if dueno is None:
        raise RuntimeError(f"No se puede leer el campo '{nombre}' de 'nulo'")
    if not hasattr(dueno, _de_python(nombre)):
        if _es_forma(dueno):
            raise RuntimeError(f"La estructura '{_nombres(dueno)[-1]}' no tiene el campo ni método '{nombre}'")
        raise RuntimeError(f"No se puede leer el campo '{nombre}' en '{tipo_de(dueno)}'")
    return getattr(dueno, _de_python(nombre))


def opcional(dueno, nombre):
    """El campo, o None si falta el campo o el dueño."""
    if dueno is None or (isinstance(dueno, dict) and nombre not in dueno):
        return None
    return campo(dueno, nombre)


def poner_campo(dueno, nombre, valor):
    if isinstance(dueno, dict):
        dueno[nombre] = valor
    else:
        setattr(dueno, _de_python(nombre), valor)


def como_mapa(valor):
    if isinstance(valor, dict):
        return valor
    if not isinstance(valor, type):
        return _campos(valor)
    # Unas opciones: cada nombre con su valor.
    if issubclass(valor, Enum):
        return {opcion.value: opcion for opcion in valor}
    clases = {nombre: clase for nombre, clase in vars(valor).items() if dataclasses.is_dataclass(clase)}
    return {nombre: clase if dataclasses.fields(clase) else clase() for nombre, clase in clases.items()}


def claves(valor):
    return list(como_mapa(valor))


def valores(valor):
    return list(como_mapa(valor).values())


def pares(valor):
    """Cada clave con su valor, o cada posición con su elemento."""
    if isinstance(valor, (list, str, bytes, bytearray)):
        return list(enumerate(valor))
    return list(como_mapa(valor).items())


def abrir_mapa(valor, *nombres, resto=False):
    campos = como_mapa(valor)
    abiertos = [campos.get(nombre) for nombre in nombres]
    if resto:
        abiertos.append({k: v for k, v in campos.items() if k not in nombres})
    return abiertos


def quitar(valores, clave):
    if isinstance(valores, dict):
        return valores.pop(clave)
    if not 0 <= clave < len(valores):
        raise IndexError(f"Índice {clave} fuera de rango (longitud {len(valores)})")
    return valores.pop(clave)


def posicion(valores, buscado):
    """Dónde está, o -1."""
    if isinstance(valores, (str, bytes, bytearray)):
        return valores.find(buscado)
    return next((i for i, valor in enumerate(valores) if valor == buscado), -1)


def partir(valor, separador):
    return valor.split(separador) if separador else list(valor)


_TILDES = str.maketrans("áàäâãéèëêíìïîóòöôõúùüûç", "aaaaaeeeeiiiiooooouuuuc") | {ord("ñ"): "n~"}


def orden(valor):
    """Para ordenar como un diccionario: sin mirar mayúsculas ni tildes, y la ñ después de la n."""
    return (valor.lower().translate(_TILDES), valor) if isinstance(valor, str) else valor


def ordenar(valores):
    return sorted(valores, key=orden)


def ordenar_por(valores, clave):
    return sorted(valores, key=lambda valor: orden(clave(valor)))


# ---------- Tareas ----------


class Tarea(threading.Thread):
    """Un trabajo que corre a la vez que el programa, con su propia copia de los datos."""

    def __init__(self, hacer, datos, sola):
        super().__init__(daemon=True)
        self.hacer, self.datos, self.sola = hacer, datos, sola
        self.resultado = self.error = None
        self.detenida = False

    def run(self):
        try:
            self.resultado = self.hacer(*self.datos)
        except Exception as error:
            self.error = error
            if self.sola:
                print(f"[paralelo] Error de ejecución: {mensaje(error)}", file=sys.stderr)

    def __deepcopy__(self, _memoria):
        return self


_TAREAS = []


def _esperar_a_las_que_trabajan():
    """El programa termina cuando no queda ninguna, o las que quedan esperan algo que ya nadie mandará."""
    quietas = 0
    while quietas < 5:
        vivas = [tarea for tarea in _TAREAS if tarea.is_alive()]
        if not vivas:
            return
        quietas = quietas + 1 if all(tarea.detenida for tarea in vivas) else 0
        vivas[0].join(0.01)


def paralelo(hacer, *datos, sola=False):
    tarea = Tarea(hacer, copy.deepcopy(datos), sola)
    if not _TAREAS:
        atexit.register(_esperar_a_las_que_trabajan)
    _TAREAS.append(tarea)
    tarea.start()
    return tarea


def esperar(tarea):
    """El resultado de una tarea, o de cada una de una lista."""
    if isinstance(tarea, list):
        return [esperar(una) for una in tarea]
    if not isinstance(tarea, Tarea):
        raise RuntimeError(f"esperar() necesita una tarea creada con 'paralelo', no '{tipo_de(tarea)}'")
    tarea.join()
    if tarea.error is not None:
        raise tarea.error
    return copy.deepcopy(tarea.resultado)


# ---------- JSON ----------


def a_json(valor, _dentro=()):
    if isinstance(valor, Enum):
        return json.dumps(valor.value, ensure_ascii=False)
    if isinstance(valor, str):
        return json.dumps(valor, ensure_ascii=False)
    if isinstance(valor, bool):
        return "true" if valor else "false"
    if isinstance(valor, float):
        return _texto_decimal(valor) if math.isfinite(valor) else "null"
    if isinstance(valor, int):
        return str(valor)
    if isinstance(valor, (bytes, bytearray)):
        return "[" + ",".join(map(str, valor)) + "]"
    if valor is None or not (_es_forma(valor) or isinstance(valor, (list, tuple, set, dict))):
        return "null"
    if any(valor is otro for otro in _dentro):
        raise RuntimeError("No se puede convertir a JSON un valor que se contiene a sí mismo")
    if len(_dentro) >= 500:
        raise RuntimeError("No se puede convertir a JSON: demasiados niveles anidados")
    dentro = (*_dentro, valor)
    if not isinstance(valor, dict) and not _es_forma(valor):
        return "[" + ",".join(a_json(v, dentro) for v in valor) + "]"
    campos = valor
    if _es_forma(valor):
        campos = _campos(valor)
        if len(_nombres(valor)) > 1:
            if not campos:
                return json.dumps(_nombres(valor)[-1], ensure_ascii=False)
            campos = {"tipo": _nombres(valor)[-1], **campos}
    return "{" + ",".join(f"{json.dumps(k, ensure_ascii=False)}:{a_json(v, dentro)}" for k, v in campos.items()) + "}"


def leer_json(escrito):
    def entero(numero):
        return int(numero) if -(1 << 63) <= int(numero) < 1 << 63 else float(numero)

    def raro(nombre):
        raise ValueError(nombre)

    try:
        return json.loads(escrito, parse_int=entero, parse_constant=raro, strict=False)
    except (ValueError, RecursionError):
        raise RuntimeError("JSON inválido") from None


# ---------- Archivos y rutas ----------


def _con_archivo(nombre, hacer, *rutas):
    try:
        return hacer()
    except UnicodeDecodeError:
        motivo = "stream did not contain valid UTF-8"
    except OSError as error:
        motivo = f"{error.strerror} (os error {error.errno})" if error.strerror else str(error)
    citadas = ", ".join(f"'{ruta}'" for ruta in rutas)
    raise RuntimeError(f"{nombre}({citadas}) falló: {motivo}")


def _leer(ruta, modo="rb"):
    with open(ruta, modo) as archivo:
        return archivo.read()


def _escribir(ruta, contenido, modo="wb"):
    with open(ruta, modo) as archivo:
        archivo.write(contenido)


def fs_read(ruta):
    return _con_archivo("fs.read", lambda: _leer(ruta).decode("utf-8"), ruta)


def fs_write(ruta, contenido):
    _con_archivo("fs.write", lambda: _escribir(ruta, contenido.encode("utf-8")), ruta)


def fs_append(ruta, contenido):
    _con_archivo("fs.append", lambda: _escribir(ruta, contenido.encode("utf-8"), "ab"), ruta)


def fs_replace(ruta, contenido):
    """Escribe a un lado y lo pone en su lugar: nadie ve el archivo a medias."""

    def cambiar():
        real = os.path.realpath(ruta)
        nuevo = f"{real}.{secrets.token_hex(8)}.tmp"
        try:
            with open(os.open(nuevo, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o666), "wb") as archivo:
                archivo.write(contenido.encode("utf-8"))
            if os.path.exists(real):
                shutil.copymode(real, nuevo)
            os.replace(nuevo, real)
        finally:
            if os.path.exists(nuevo):
                os.remove(nuevo)

    _con_archivo("fs.replace", cambiar, ruta)


def fs_exists(ruta):
    return os.path.exists(ruta)


def fs_remove(ruta):
    _con_archivo("fs.remove", lambda: os.remove(ruta), ruta)


def fs_remove_dir(ruta, todo=False):
    if not todo:
        return _con_archivo("fs.remove_dir", lambda: os.rmdir(ruta), ruta)
    real = _con_archivo("fs.remove_dir", lambda: os.path.realpath(ruta, strict=True), ruta)
    # Una variable equivocada no debe borrar el disco ni la carpeta personal.
    for suya in (os.path.expanduser("~"), os.getcwd()):
        dentro = os.path.normcase(os.path.realpath(suya)) + os.sep
        if dentro.startswith(os.path.normcase(real).rstrip(os.sep) + os.sep):
            raise RuntimeError(f"fs.remove_dir('{ruta}') falló: esa carpeta contiene tu carpeta personal o la actual")
    return _con_archivo("fs.remove_dir", lambda: shutil.rmtree(ruta), ruta)


def fs_mkdir(ruta):
    _con_archivo("fs.mkdir", lambda: os.makedirs(ruta, exist_ok=True), ruta)


def fs_copy(desde, hasta):
    def copiar():
        shutil.copy(desde, hasta)
        return os.path.getsize(hasta)

    return _con_archivo("fs.copy", copiar, desde, hasta)


def fs_rename(desde, hasta):
    _con_archivo("fs.rename", lambda: os.replace(desde, hasta), desde, hasta)


def fs_stat(ruta):
    hay = os.path.exists(ruta)
    return {
        "name": os.path.basename(ruta.rstrip("/")) or ruta,
        "exists": hay,
        "is_dir": os.path.isdir(ruta),
        "is_file": os.path.isfile(ruta),
        "size": os.path.getsize(ruta) if hay else 0,
    }


def fs_list(carpeta):
    def listar():
        with os.scandir(carpeta) as entradas:
            hechas = []
            for una in entradas:
                es_carpeta = una.is_dir(follow_symlinks=False)
                tamano = una.stat(follow_symlinks=False).st_size
                hechas.append({"name": una.name, "path": una.path.replace("\\", "/"), "is_dir": es_carpeta, "size": tamano})
        return sorted(hechas, key=lambda una: (not una["is_dir"], una["name"].lower()))

    return _con_archivo("fs.list", listar, carpeta)


def fs_walk(carpeta):
    """Los archivos de una carpeta y de las que tiene dentro."""
    hallados = []

    def recorrer(actual, hondura):
        if hondura > 10 or len(hallados) >= 2000:
            return
        try:
            nombres = os.listdir(actual)
        except OSError:
            return
        for nombre in nombres:
            if nombre in (".git", "target", "node_modules"):
                continue
            ruta = f"{actual.rstrip('/')}/{nombre}"
            if os.path.isdir(ruta):
                recorrer(ruta, hondura + 1)
            else:
                hallados.append(ruta.replace("\\", "/"))

    recorrer(carpeta, 0)
    return hallados


def fs_read_bytes(ruta):
    return list(_con_archivo("fs.read_bytes", lambda: _leer(ruta), ruta))


def fs_write_bytes(ruta, datos):
    crudos = bytes(datos) if isinstance(datos, (bytes, bytearray)) else bytes(min(255, max(0, b)) for b in datos)
    _con_archivo("fs.write_bytes", lambda: _escribir(ruta, crudos), ruta)


def path_join(a, b):
    if b.startswith("/") or not a:
        return b
    return a + b if a.endswith("/") else f"{a}/{b}"


def path_name(ruta):
    return ruta.replace("\\", "/").rstrip("/").split("/")[-1] if os.name == "nt" else ruta.rstrip("/").split("/")[-1]


def path_ext(ruta):
    hallada = re.search(r"[^/]\.([^./]*)$", ruta)
    return hallada[1] if hallada else ""


def path_parent(ruta):
    hallada = re.match(r"^(.*)/[^/]+/*$", ruta.replace("\\", "/") if os.name == "nt" else ruta, re.S)
    return hallada[1] if hallada else ""


# ---------- Sistema ----------


def os_env(nombre):
    if nombre not in os.environ:
        raise RuntimeError(f"La variable de entorno '{nombre}' no está definida")
    return os.environ[nombre]


def os_cwd():
    return os.getcwd().replace("\\", "/")


def os_name():
    return {"Darwin": "macos"}.get(platform.system(), platform.system().lower())


def os_run(programa, argumentos=None, entrada=None):
    """Ejecuta un programa. Los argumentos van aparte: nunca pasan por una terminal."""
    try:
        hecho = subprocess.run(
            [programa, *(texto(a) for a in argumentos or [])], input=(entrada or "").encode(), capture_output=True, check=False
        )
    except OSError as error:
        raise RuntimeError(f"No se pudo ejecutar '{programa}': {error.strerror} (os error {error.errno})") from None
    salida, error = (dicho.decode("utf-8", "replace") for dicho in (hecho.stdout, hecho.stderr))
    return {"codigo": hecho.returncode, "salida": salida, "error": error}


def os_launch_window(direccion, _ancho=None, _alto=None):
    return webbrowser.open(direccion)


def puente(lenguaje, codigo):
    """Ejecuta código de otro lenguaje y da lo que muestra."""
    programas = {"python": [sys.executable, "-c"], "js": ["node", "-e"], "node": ["node", "-e"]}
    if lenguaje not in programas:
        no_disponible(f"puente {lenguaje}")
    programa, *opciones = programas[lenguaje]
    hecho = os_run(programa, [*opciones, codigo])
    if hecho["codigo"]:
        raise RuntimeError(f"El puente a {lenguaje} falló: {hecho['error'].strip()}")
    return hecho["salida"].rstrip("\r\n")


def umbrix_identidad(valor):
    return 0 if valor is None or isinstance(valor, (int, float, str, bool)) else id(valor)


def umbrix_llamar(accion, valores, con_nombre=None):
    return accion(*valores, **(con_nombre or {}))


def umbrix_firma(accion):
    """Cómo se llama a una acción: su nombre, y el de cada parámetro con su tipo."""

    def tipo(pista):
        es_clase = isinstance(pista, type) and not hasattr(pista, "__origin__")
        escrito = pista if isinstance(pista, str) else pista.__name__ if es_clase else str(pista).split("typing.")[-1]
        if escrito.endswith(" | None"):
            return tipo(escrito.removesuffix(" | None")) + "?"
        lista, mapa = re.fullmatch(r"list\[(.*)\]", escrito), re.fullmatch(r"dict\[str, (.*)\]", escrito)
        if lista or mapa:
            return f"[{tipo(lista[1])}]" if lista else f"map<text, {tipo(mapa[1])}>"
        return {"str": "text", "dict": "map", "list": "[any]", "bytearray": "bytes", "Any": "any", "_empty": "any"}.get(escrito, escrito)

    parametros = [
        {"nombre": p.name, "tipo": tipo(p.annotation), "opcional": p.default is not p.empty}
        for p in inspect.signature(accion).parameters.values()
    ]
    return {"nombre": accion.__name__, "parametros": parametros}


# ---------- Fechas ----------


_MESES = "enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre".split()


_DIAS = "lunes martes miércoles jueves viernes sábado domingo".split()


def _fecha(ms, utc):
    fecha = datetime(1970, 1, 1, tzinfo=timezone.utc) + timedelta(seconds=ms // 1000)
    return fecha if utc else fecha.astimezone()


def _milisegundos(campos, utc):
    try:
        fecha = datetime(*campos, tzinfo=timezone.utc) if utc else datetime(*campos).astimezone()
    except ValueError:
        a, m, d, h, mi, s = campos
        raise RuntimeError(f"Fecha u hora inexistente: {a:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}") from None
    return round((fecha - datetime(1970, 1, 1, tzinfo=timezone.utc)).total_seconds()) * 1000


def time_now():
    return time.time_ns() // 1_000_000


def time_format(ms, patron, utc=False):
    f = _fecha(ms, utc)
    partes = {
        "YYYY": f"{f.year:04}", "AAAA": f"{f.year:04}", "MMMM": _MESES[f.month - 1], "MM": f"{f.month:02}",
        "DD": f"{f.day:02}", "dddd": _DIAS[f.weekday()], "HH": f"{f.hour:02}", "mm": f"{f.minute:02}", "ss": f"{f.second:02}",
    }
    return re.sub("YYYY|AAAA|MMMM|MM|DD|dddd|HH|mm|ss", lambda hallada: partes[hallada[0]], patron)


def time_today():
    return time_format(time_now(), "YYYY-MM-DD", True)


def time_clock():
    return time_format(time_now(), "HH:mm:ss", True)


def time_iso():
    return time_format(time_now(), "YYYY-MM-DDTHH:mm:ss", True) + "Z"


def time_parse(escrita):
    """Los milisegundos de 'AAAA-MM-DD HH:mm:ss' o 'DD/MM/AAAA'."""
    hallada = re.fullmatch(
        r"(?:([0-9]{1,4})-([0-9]{1,4})-([0-9]{1,4})|([0-9]{1,4})/([0-9]{1,4})/([0-9]{1,4}))"
        r"(?:[T ]\s*(?:([0-9]{1,4}):([0-9]{1,4})(?::([0-9]{1,4})(?:\.([0-9]+))?)?)?(?:([Zz])|([+-])([0-9]{1,4}):([0-9]{1,4}))?)?",
        escrita.strip(),
    )
    if not hallada:
        raise RuntimeError(f"No se pudo leer la fecha '{escrita}' (usa AAAA-MM-DD HH:mm:ss)")
    p = hallada.groups()
    dia = (p[0], p[1], p[2]) if p[0] is not None else (p[5], p[4], p[3])
    campos = [int(n) for n in (*dia, p[6] or 0, p[7] or 0, p[8] or 0)]
    desfase = 0
    if p[11]:
        desfase = (-1 if p[11] == "-" else 1) * (int(p[12]) * 60 + int(p[13])) * 60_000
    con_zona = p[10] is not None or p[11] is not None
    return _milisegundos(campos, con_zona) - desfase + int((p[9] or "").ljust(3, "0")[:3])


def time_parts(ms, utc=False):
    f = _fecha(ms, utc)
    return {
        "anio": f.year, "mes": f.month, "dia": f.day, "hora": f.hour, "minuto": f.minute, "segundo": f.second,
        "dia_semana": f.isoweekday(),
    }


def time_make(partes, utc=False):
    inicio = {"anio": 1970, "mes": 1, "dia": 1, "hora": 0, "minuto": 0, "segundo": 0}
    return _milisegundos([partes.get(clave, valor) for clave, valor in inicio.items()], utc)


# ---------- Criptografía ----------


def crypto_sha256(valor):
    return hashlib.sha256(valor.encode()).hexdigest()


def crypto_sha256_file(ruta):
    return _con_archivo("crypto.sha256_file", lambda: hashlib.sha256(_leer(ruta)).hexdigest(), ruta)


def crypto_b64_encode(valor):
    return base64.b64encode(valor.encode()).decode()


def crypto_b64_decode(valor):
    try:
        return base64.b64decode(valor, validate=True).decode()
    except ValueError:
        raise RuntimeError("Base64 inválido") from None


def crypto_uuid():
    return str(uuid.uuid4())


def crypto_random_hex(cuantos):
    return secrets.token_hex(cuantos)


def crypto_hash_password(clave):
    """Para guardar una contraseña. Es el mismo formato de Umbrix: sirven las que ya había."""
    sal, vueltas = secrets.token_bytes(16), 600_000
    hecho = hashlib.pbkdf2_hmac("sha256", clave.encode(), sal, vueltas)
    return f"pbkdf2-sha256${vueltas}${sal.hex()}${hecho.hex()}"


def crypto_verify_password(clave, guardada):
    try:
        tipo, vueltas, sal, esperado = guardada.split("$")
        if tipo != "pbkdf2-sha256" or not 0 < int(vueltas) <= 10_000_000:
            return False
        hecho = hashlib.pbkdf2_hmac("sha256", clave.encode(), bytes.fromhex(sal), int(vueltas))
        return hmac.compare_digest(hecho, bytes.fromhex(esperado))
    except ValueError:
        return False


# ---------- Expresiones regulares ----------


@functools.lru_cache(maxsize=256)
def _regex(patron):
    """Escribe el patrón como lo entiende Python."""
    opciones = re.match(r"\(\?([ims]+)\)", patron)
    resto = patron[opciones.end():] if opciones else patron
    escrito, dentro, i = "", False, 0
    while i < len(resto):
        c, siguiente = resto[i], resto[i + 1:i + 2]
        if c == "\\" and siguiente:
            i += 2
            nombrado = re.match(r"\\k<(\w+)>", resto[i - 2:])
            if nombrado:
                escrito += f"(?P={nombrado[1]})"
                i += len(nombrado[0]) - 2
            elif siguiente in "zZ":
                escrito += r"\Z"
            elif siguiente in "dD":
                cifras = "0-9" if siguiente == "d" else "^0-9"
                escrito += "0-9" if dentro and siguiente == "d" else f"[{cifras}]"
            else:
                escrito += c + siguiente
            continue
        if dentro:
            dentro = c != "]"
            escrito += "\\[" if c == "[" else c
        elif c == "[":
            dentro = True
            escrito += c
        elif c == "$" and not (opciones and "m" in opciones[1]):
            escrito += r"\Z"
        elif resto.startswith("(?<", i) and resto[i + 3:i + 4] not in ("=", "!"):
            escrito += "(?P<"
            i += 3
            continue
        else:
            escrito += c
        i += 1
    marcas = 0
    for letra in opciones[1] if opciones else "":
        marcas |= {"i": re.I, "m": re.M, "s": re.S}[letra]
    try:
        return re.compile(escrito, marcas)
    except re.error as error:
        raise RuntimeError(f"Expresión regular inválida '{patron}': {error}") from None


def _coincidencia(hallada):
    return {
        "texto": hallada[0], "inicio": hallada.start(), "fin": hallada.end(),
        "grupos": list(hallada.groups()), "nombres": hallada.groupdict(),
    }


def regex_is_match(patron, valor):
    return _regex(patron).search(valor) is not None


def regex_find_all(patron, valor):
    return [h[1] if h.re.groups and h[1] is not None else h[0] for h in _regex(patron).finditer(valor)]


def regex_replace(patron, nuevo, valor):
    return _regex(patron).sub(lambda _: nuevo, valor)


def regex_search(patron, valor, desde=0):
    hallada = _regex(patron).search(valor, max(0, desde)) if desde <= len(valor) else None
    return _coincidencia(hallada) if hallada else None


def regex_matches(patron, valor):
    return [_coincidencia(hallada) for hallada in _regex(patron).finditer(valor)]


def regex_split(patron, valor):
    partes, ultimo = [], 0
    for hallada in _regex(patron).finditer(valor):
        if hallada[0]:
            partes.append(valor[ultimo:hallada.start()])
            ultimo = hallada.end()
    return [*partes, valor[ultimo:]]


# ---------- CSV ----------


def csv_parse(escrito, separador=","):
    if len(separador) != 1 or separador in '"\n':
        raise RuntimeError("El separador debe ser un solo carácter")
    filas, fila, celda, entre_comillas, i = [], [], "", False, 0
    escrito = escrito.removeprefix("\ufeff")

    def cerrar():
        nonlocal celda, entre_comillas
        fila.append(celda if entre_comillas else celda.strip())
        celda, entre_comillas = "", False

    while i < len(escrito):
        c = escrito[i]
        if c == '"' and not entre_comillas and not celda.strip():
            entre_comillas, celda, i = True, "", i + 1
            while i < len(escrito):
                if escrito[i] != '"':
                    celda += escrito[i]
                elif escrito[i + 1:i + 2] == '"':
                    celda, i = celda + '"', i + 1
                else:
                    break
                i += 1
        elif c == separador:
            cerrar()
        elif c == "\n":
            vacia = not fila and not entre_comillas and not celda.strip()
            cerrar()
            if not vacia:
                filas.append(fila)
            fila = []
        elif not entre_comillas or c.strip():
            celda += c
        i += 1
    if fila or entre_comillas or celda.strip():
        cerrar()
        filas.append(fila)
    return filas


# ---------- Bytes ----------


def _vistos(valor, nombre):
    if isinstance(valor, (bytes, bytearray)):
        return bytes(valor)
    if isinstance(valor, list):
        return bytes(_byte(b) for b in valor)
    if isinstance(valor, str):
        raise RuntimeError(f"{nombre}() espera bytes, no un texto: conviértelo con bytes.de_texto(texto)")
    raise RuntimeError(f"{nombre}() espera bytes, no '{tipo_de(valor)}'")


def _crudos(valor, nombre):
    return valor.encode() if isinstance(valor, str) else _vistos(valor, nombre)


def _byte(valor):
    if not isinstance(valor, int):
        raise RuntimeError(f"Un byte es un 'int', no '{tipo_de(valor)}'")
    if not 0 <= valor <= 255:
        raise RuntimeError(f"Un byte va de 0 a 255, no {valor}")
    return valor


def _codificacion(nombre):
    conocidas = {
        "utf8": "utf-8", "ascii": "utf-8", "usascii": "utf-8", "utf16": "utf-16", "utf16le": "utf-16le", "utf16be": "utf-16be",
        "latin1": "latin-1", "iso88591": "latin-1", "windows1252": "windows-1252", "cp1252": "windows-1252", "ansi": "windows-1252",
    }
    clave = re.sub("[-_ ]", "", nombre.lower())
    if clave not in conocidas:
        raise RuntimeError(
            f"Codificación desconocida '{nombre}': usa \"utf-8\", \"utf-16\", \"utf-16le\", \"utf-16be\", \"latin-1\" o \"windows-1252\""
        )
    return conocidas[clave]


def bytes_nuevo(cuantos=0, valor=0):
    if not 0 <= cuantos <= 1 << 30:
        raise RuntimeError(f"bytes.nuevo() crea entre 0 y 1073741824 bytes, no {cuantos}")
    return bytearray([_byte(valor)]) * cuantos


def bytes_de_lista(valor):
    return bytearray(_vistos(valor, "bytes.de_lista"))


def bytes_a_lista(valor):
    return list(_vistos(valor, "bytes.a_lista"))


def bytes_de_texto(valor, codificacion="utf-8"):
    tipo = _codificacion(codificacion)
    if tipo == "utf-16":
        return bytearray(b"\xff\xfe" + valor.encode("utf-16le"))
    salida = bytearray()
    try:
        return bytearray(valor.encode(tipo))
    except UnicodeEncodeError:
        for letra in valor:
            # Los cinco huecos de Windows-1252 se guardan tal cual.
            if tipo == "windows-1252" and letra in "\x81\x8d\x8f\x90\x9d":
                salida.append(ord(letra))
                continue
            try:
                salida += letra.encode(tipo)
            except UnicodeEncodeError:
                raise RuntimeError(f"La letra '{letra}' no existe en {codificacion}: usa \"utf-8\"") from None
    return salida


def bytes_a_texto(valor, codificacion="utf-8"):
    datos, tipo = _vistos(valor, "bytes.a_texto"), _codificacion(codificacion)
    if tipo == "utf-8":
        try:
            return datos.decode("utf-8").removeprefix("\ufeff")
        except UnicodeDecodeError as error:
            raise RuntimeError(
                f"Estos bytes no son texto UTF-8 (falla en la posición {error.start}). Mira cuál es con bytes.codificacion(datos)"
            ) from None
    if tipo.startswith("utf-16"):
        if datos[:2] == b"\xfe\xff" and tipo != "utf-16le":
            tipo, datos = "utf-16be", datos[2:]
        elif datos[:2] == b"\xff\xfe" and tipo != "utf-16be":
            datos = datos[2:]
        if len(datos) % 2:
            raise RuntimeError("Un texto UTF-16 tiene una cantidad par de bytes")
        try:
            return datos.decode("utf-16be" if tipo == "utf-16be" else "utf-16le")
        except UnicodeDecodeError:
            raise RuntimeError("Estos bytes no son texto UTF-16") from None
    if tipo == "latin-1":
        return datos.decode("latin-1")
    return "".join(chr(b) if b in (0x81, 0x8D, 0x8F, 0x90, 0x9D) else bytes([b]).decode("windows-1252") for b in datos)


def bytes_codificacion(valor):
    datos = _vistos(valor, "bytes.codificacion")
    for marca, nombre in ((b"\xef\xbb\xbf", "utf-8"), (b"\xff\xfe", "utf-16le"), (b"\xfe\xff", "utf-16be")):
        if datos.startswith(marca):
            return nombre
    muestra = datos[: min(len(datos), 4096) & ~1]
    if len(muestra) >= 4:
        mitad, pares_, impares = len(muestra) // 2, muestra[::2].count(0), muestra[1::2].count(0)
        if impares * 10 >= mitad * 7 and pares_ * 10 < mitad:
            return "utf-16le"
        if pares_ * 10 >= mitad * 7 and impares * 10 < mitad:
            return "utf-16be"
    try:
        datos.decode("utf-8")
        return "utf-8"
    except UnicodeDecodeError as error:
        # Lo último puede ser una letra que quedó cortada.
        return "utf-8" if error.reason == "unexpected end of data" else "windows-1252"


def bytes_leer(ruta, desde=0, cuantos=None):
    def leer():
        with open(ruta, "rb") as archivo:
            total = archivo.seek(0, os.SEEK_END)
            archivo.seek(max(0, total + desde) if desde < 0 else desde)
            return bytearray(archivo.read() if cuantos is None else archivo.read(max(0, cuantos)))

    return _con_archivo("bytes.leer", leer, ruta)


def bytes_escribir(ruta, datos, agrega=False):
    _con_archivo("bytes.escribir", lambda: _escribir(ruta, _crudos(datos, "bytes.escribir"), "ab" if agrega else "wb"), ruta)


def bytes_unir(partes):
    return bytearray(b"".join(_crudos(parte, "bytes.unir") for parte in partes))


def bytes_agregar(destino, valor):
    destino.extend(_crudos(valor, "bytes.agregar"))


def _en_bytes(valor, tamano, al_reves):
    if not 1 <= tamano <= 8:
        raise RuntimeError(f"Un entero ocupa entre 1 y 8 bytes, no {tamano}")
    bits = tamano * 8
    if tamano < 8 and not -(1 << (bits - 1)) <= valor < 1 << bits:
        raise RuntimeError(f"{valor} no cabe en {tamano} byte(s)")
    return (valor & ((1 << bits) - 1)).to_bytes(tamano, "big" if al_reves else "little")


def _formato_decimal(tamano, al_reves):
    if tamano not in (4, 8):
        raise RuntimeError("Un decimal ocupa 4 u 8 bytes")
    return (">" if al_reves else "<") + ("f" if tamano == 4 else "d")


def _lugar(posicion_, tamano, total):
    if posicion_ < 0 or posicion_ + tamano > total:
        raise RuntimeError(f"No hay {tamano} byte(s) en la posición {posicion_}: son {total} en total")
    return posicion_


def bytes_agregar_entero(destino, valor, tamano, al_reves=False):
    destino.extend(_en_bytes(valor, tamano, al_reves))


def bytes_agregar_decimal(destino, valor, tamano, al_reves=False):
    destino.extend(struct.pack(_formato_decimal(tamano, al_reves), valor))


def bytes_entero(valor, desde, tamano, al_reves=False, con_signo=False):
    datos = _vistos(valor, "bytes.entero")
    if not 1 <= tamano <= 8:
        raise RuntimeError(f"Un entero ocupa entre 1 y 8 bytes, no {tamano}")
    trozo = datos[_lugar(desde, tamano, len(datos)):desde + tamano]
    return int.from_bytes(trozo, "big" if al_reves else "little", signed=con_signo or tamano == 8)


def bytes_decimal(valor, desde, tamano, al_reves=False):
    datos, formato = _vistos(valor, "bytes.decimal"), _formato_decimal(tamano, al_reves)
    return struct.unpack_from(formato, datos, _lugar(desde, tamano, len(datos)))[0]


def bytes_poner(destino, desde, valor):
    trozo = _crudos(valor, "bytes.poner")
    destino[_lugar(desde, len(trozo), len(destino)):desde + len(trozo)] = trozo


def bytes_poner_entero(destino, desde, valor, tamano, al_reves=False):
    trozo = _en_bytes(valor, tamano, al_reves)
    destino[_lugar(desde, tamano, len(destino)):desde + tamano] = trozo


def bytes_buscar(valor, buscado, desde=0):
    return _vistos(valor, "bytes.buscar").find(_crudos(buscado, "bytes.buscar"), max(0, desde))


def bytes_hex(valor):
    return _crudos(valor, "bytes.hex").hex()


def bytes_de_hex(escrito):
    cifras = re.sub(r"\s", "", escrito)
    mala = re.search("[^0-9a-fA-F]", cifras)
    if mala:
        raise RuntimeError(f"'{mala[0]}' no es una cifra hexadecimal")
    if len(cifras) % 2:
        raise RuntimeError("Cada byte son dos cifras hexadecimales: falta una")
    return bytearray.fromhex(cifras)


def bytes_base64(valor, para_direcciones=False):
    datos = _crudos(valor, "bytes.base64")
    return base64.urlsafe_b64encode(datos).decode().rstrip("=") if para_direcciones else base64.b64encode(datos).decode()


def _de_base(escrito, bits, nombre, valor_de):
    datos, cola, tiene, termino = bytearray(), 0, 0, False
    for letra in re.sub(r"\s", "", escrito):
        if letra == "=":
            termino = True
            continue
        valor = -1 if termino else valor_de(letra)
        if valor < 0:
            raise RuntimeError(f"'{letra}' no puede ir ahí en un texto {nombre}")
        cola, tiene = cola << bits | valor, tiene + bits
        if tiene >= 8:
            tiene -= 8
            datos.append(cola >> tiene)
        cola &= (1 << tiene) - 1
    if tiene >= bits or cola:
        raise RuntimeError(f"El texto {nombre} está incompleto")
    return datos


def bytes_de_base64(escrito):
    letras = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    return _de_base(escrito, 6, "Base64", lambda c: letras.find({"-": "+", "_": "/"}.get(c, c)))


def bytes_base32(valor):
    return base64.b32encode(_crudos(valor, "bytes.base32")).decode()


def bytes_de_base32(escrito):
    return _de_base(escrito, 5, "Base32", lambda c: "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".find(c.upper()))


def bytes_crc32(valor, previo=0):
    return zlib.crc32(_crudos(valor, "bytes.crc32"), previo)


def bytes_adler32(valor, previo=1):
    return zlib.adler32(_crudos(valor, "bytes.adler32"), previo)


def bytes_sha256(valor):
    return hashlib.sha256(_crudos(valor, "bytes.sha256")).hexdigest()


def _ventana(formato):
    ventanas = {"zlib": 15, "gzip": 31, "deflate": -15}
    if formato not in ventanas:
        raise RuntimeError(f"Compresión desconocida '{formato}': usa \"zlib\", \"gzip\" o \"deflate\"")
    return ventanas[formato]


def bytes_comprimir(valor, formato="zlib", nivel=6):
    compresor = zlib.compressobj(nivel, zlib.DEFLATED, _ventana(formato))
    return bytearray(compresor.compress(_crudos(valor, "bytes.comprimir")) + compresor.flush())


def bytes_descomprimir(valor, formato="zlib", maximo=100 << 20):
    """Con un tope: unos pocos bytes comprimidos pueden pedir toda la memoria."""
    descompresor = zlib.decompressobj(_ventana(formato))
    try:
        datos = descompresor.decompress(_vistos(valor, "bytes.descomprimir"), maximo)
    except zlib.error as error:
        raise RuntimeError(f"Los datos comprimidos están dañados: {error}") from None
    if descompresor.unconsumed_tail:
        raise RuntimeError(
            f"Al descomprimir pasa de {maximo} bytes, el máximo permitido. Si confías en los datos, pide un máximo mayor"
        )
    if not descompresor.eof:
        raise RuntimeError("Los datos comprimidos están dañados: terminan antes de tiempo")
    return bytearray(datos)


# ---------- XML ----------


def xml_trocear(escrito, desde=0, cuantos=None):
    """Las etiquetas y los textos de un XML, en orden, y dónde sigue."""
    nombres = {"amp": "&", "lt": "<", "gt": ">", "quot": '"', "apos": "'"}
    etiqueta, espacios = re.compile(r"[A-Za-z_:\x80-\U0010ffff][-.\w:\x80-\U0010ffff]*"), re.compile(r"[ \t\r\n]+")
    en, cuantos, total = max(0, desde), 1 << 62 if cuantos is None else max(1, cuantos), len(escrito)
    trozos, palabras = [], None

    def mal(motivo):
        numero = escrito[:en].count("\n") + 1
        raise RuntimeError(f"XML inválido en la línea {numero}: {motivo}")

    def leer(crudo):
        def cambiar(hallada):
            if hallada[1] is None:
                mal("un '&' suelto se escribe &amp;")
            nombre = hallada[1][:-1]
            if nombre in nombres:
                return nombres[nombre]
            numero = re.fullmatch(r"#(?:x([0-9a-fA-F]+)|([0-9]+))", nombre)
            n = int(numero[1], 16) if numero and numero[1] else int(numero[2]) if numero else 0
            if not ((n >= 32 or n in (9, 10, 13)) and n <= 0x10FFFF and not 0xD800 <= n < 0xE000):
                mal(f"no se conoce '&{nombre};'")
            return chr(n)

        return re.sub(r"&([^;]{0,11};)?", cambiar, re.sub(r"\r\n?", "\n", crudo))

    def hasta(marca, salto, motivo):
        fin = escrito.find(marca, en + salto)
        return fin if fin >= 0 else mal(motivo)

    def tomar(patron):
        nonlocal en
        hallada = patron.match(escrito, en)
        if hallada:
            en = hallada.end()
        return hallada

    def nombre_aqui():
        hallada = tomar(etiqueta)
        return hallada[0] if hallada else mal("se esperaba un nombre. Un '<' suelto se escribe &lt;")

    if en == 0 and escrito.startswith("\ufeff"):
        en = 1
    while en < total:
        abre = escrito.find("<", en)
        abre = total if abre < 0 else abre
        if abre > en:
            palabras, en = (palabras or "") + leer(escrito[en:abre]), abre
        if en >= total:
            break
        if escrito.startswith("<![CDATA[", en):
            fin = hasta("]]>", 9, "un CDATA sin terminar")
            palabras, en = (palabras or "") + escrito[en + 9:fin], fin + 3
            continue
        if escrito.startswith("<!--", en):
            en = hasta("-->", 4, "un comentario sin terminar") + 3
            continue
        if escrito.startswith("<?", en):
            en = hasta("?>", 0, "una instrucción sin terminar") + 2
            continue
        if escrito.startswith("<!", en):
            hondura, comilla, fin = 0, "", -1
            for i in range(en, total):
                c = escrito[i]
                if comilla:
                    comilla = "" if c == comilla else comilla
                elif c in "\"'":
                    comilla = c
                elif c in "<[":
                    hondura += 1
                elif c in "]>":
                    hondura -= 1
                    if c == ">" and hondura <= 0:
                        fin = i
                        break
            if fin < 0:
                mal("un DOCTYPE sin terminar")
            en = fin + 1
            continue
        if palabras is not None:
            trozos.append(palabras)
            palabras = None
        if len(trozos) >= cuantos:
            break
        en += 1
        if escrito.startswith("/", en):
            en += 1
            cerrada = nombre_aqui()
            tomar(espacios)
            if not escrito.startswith(">", en):
                mal("una etiqueta de cierre mal escrita")
            en += 1
            trozos.append([cerrada])
            continue
        abierta, atributos = nombre_aqui(), {}
        while True:
            separado = tomar(espacios)
            if escrito.startswith(">", en):
                en += 1
                trozos.append([abierta, atributos])
                break
            if escrito.startswith("/>", en):
                en += 2
                trozos.extend([[abierta, atributos], [abierta]])
                break
            if en >= total:
                mal("una etiqueta sin terminar")
            if not separado:
                mal("falta un espacio antes de un atributo")
            clave = nombre_aqui()
            tomar(espacios)
            if not escrito.startswith("=", en):
                mal(f"el atributo '{clave}' no tiene valor")
            en += 1
            tomar(espacios)
            comilla = escrito[en:en + 1]
            if comilla not in ('"', "'"):
                mal(f"el valor de '{clave}' va entre comillas")
            en += 1
            fin = hasta(comilla, 0, f"falta cerrar las comillas de '{clave}'")
            if "<" in escrito[en:fin]:
                mal("un '<' dentro de un atributo se escribe &lt;")
            valor = leer(escrito[en:fin])
            en = fin + 1
            if clave in atributos:
                mal(f"el atributo '{clave}' está dos veces")
            if len(atributos) >= 1000:
                mal("una etiqueta con demasiados atributos")
            atributos[clave] = valor
    if palabras is not None:
        trozos.append(palabras)
    return [trozos, -1 if en >= total else en]


# ---------- Canales ----------


class Canal:
    """Por donde las tareas se pasan valores. Cada uno viaja como una copia."""

    def __init__(self, cabida=None):
        self.cabida = max(1, cabida) if cabida is not None else None
        self.esperan, self.cerrado, self.cambio = [], False, threading.Condition()

    def __deepcopy__(self, _memoria):
        return self

    def espera(self, listo, segundos=None):
        tarea = threading.current_thread()
        tarea.detenida = segundos is None
        try:
            return self.cambio.wait_for(listo, segundos)
        finally:
            tarea.detenida = False

    def __iter__(self):
        while True:
            with self.cambio:
                self.espera(lambda: self.esperan or self.cerrado)
                if not self.esperan:
                    return
                valor = self.esperan.pop(0)
                self.cambio.notify_all()
            yield valor


def canal_crear(cabida=None):
    return Canal(cabida)


def canal_enviar(canal, valor):
    with canal.cambio:
        canal.espera(lambda: canal.cerrado or canal.cabida is None or len(canal.esperan) < canal.cabida)
        if canal.cerrado:
            raise RuntimeError("El canal está cerrado")
        canal.esperan.append(copy.deepcopy(valor))
        canal.cambio.notify_all()


def canal_recibir(canal, ms=None):
    """El siguiente valor, o None si el canal se cerró y ya no queda nada."""
    with canal.cambio:
        hay = canal.espera(lambda: canal.esperan or canal.cerrado, None if ms is None else max(0, ms) / 1000)
        if not hay:
            raise RuntimeError("No llegó nada al canal a tiempo")
        if not canal.esperan:
            return None
        valor = canal.esperan.pop(0)
        canal.cambio.notify_all()
        return valor


def canal_cerrar(canal):
    with canal.cambio:
        canal.cerrado = True
        canal.cambio.notify_all()


_TURNOS = {}


_TURNOS_CERROJO = threading.Lock()


def canal_turno(nombre, hacer):
    """Solo una tarea a la vez hace lo que tiene ese nombre."""
    with _TURNOS_CERROJO:
        turno = _TURNOS.setdefault(nombre, threading.RLock())
    with turno:
        return hacer()


# ---------- SQLite ----------


_ABIERTAS = threading.local()


def _conectar(ruta):
    abiertas = _ABIERTAS.__dict__.setdefault("todas", {})
    real = os.path.realpath(ruta)
    if real in abiertas:
        return abiertas[real][0], False
    return sqlite3.connect(ruta, timeout=5, isolation_level=None), True


def _sentencias(sql):
    """Una por una: con parámetros solo puede haber una."""
    actual, hechas = "", []
    for trozo in re.split("(;)", sql):
        actual += trozo
        if trozo == ";" and sqlite3.complete_statement(actual):
            hechas.append(actual)
            actual = ""
    return [s for s in [*hechas, actual] if re.sub(r"--[^\n]*|/\*.*?\*/|[\s;]", "", s, flags=re.S)]


def _consultar(ruta, sql, parametros):
    for i, valor in enumerate(parametros or []):
        if isinstance(valor, (list, dict)) or (_es_forma(valor) and vars(valor)):
            raise RuntimeError(f"El parámetro {i + 1} es '{tipo_de(valor)}'; guarda listas y mapas con json.stringify()")
    dados = [texto(v) if isinstance(v, Enum) or _es_forma(v) else v for v in parametros or []]
    base, es_nueva = _conectar(ruta)
    try:
        antes, filas = base.total_changes, []
        sentencias = _sentencias(sql)
        if dados and len(sentencias) > 1:
            raise RuntimeError("Con parámetros solo se admite una sentencia por llamada")
        for sentencia in sentencias:
            hecho = base.execute(sentencia, dados)
            columnas = [c[0] for c in hecho.description or []]
            filas = [{c: list(v) if isinstance(v, bytes) else v for c, v in zip(columnas, fila)} for fila in hecho]
        return filas, base.total_changes - antes
    except sqlite3.Error as error:
        raise RuntimeError(str(error)) from None
    finally:
        if es_nueva:
            base.close()


def sqlite_exec(ruta, sql, parametros=None):
    """Cuántas filas cambió."""
    return _consultar(ruta, sql, parametros)[1]


def sqlite_query(ruta, sql, parametros=None):
    return _consultar(ruta, sql, parametros)[0]


def sqlite_transaction(ruta, hacer):
    """Todo lo que haga se guarda junto, o nada si falla."""
    base, es_nueva = _conectar(ruta)
    abiertas, real = _ABIERTAS.todas, os.path.realpath(ruta)
    hondura = 1 if es_nueva else abiertas[real][1] + 1
    abiertas[real] = (base, hondura)
    base.execute("BEGIN IMMEDIATE" if es_nueva else f"SAVEPOINT umbrix_{hondura}")
    try:
        valor = hacer()
        base.execute("COMMIT" if es_nueva else f"RELEASE umbrix_{hondura}")
        return valor
    except BaseException:
        if es_nueva and base.in_transaction:
            base.execute("ROLLBACK")
        elif not es_nueva:
            base.execute(f"ROLLBACK TO umbrix_{hondura}")
            base.execute(f"RELEASE umbrix_{hondura}")
        raise
    finally:
        if es_nueva:
            del abiertas[real]
            base.close()
        else:
            abiertas[real] = (base, hondura - 1)


# ---------- HTTP ----------


class _SinSeguir(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


# Lo que se le puede decir a otro sitio. Cualquier otra cabecera podría ser una clave.
_PARA_CUALQUIERA = frozenset(
    "accept accept-language cache-control content-language content-type if-modified-since if-none-match range user-agent".split()
)


def _pedir(metodo, direccion, cuerpo=None, cabeceras=None, segundos=None):
    if not re.match(r"https?://", direccion, re.I):
        if "://" in direccion:
            raise RuntimeError("solo se admiten direcciones http:// y https://")
        direccion = "http://" + direccion
    metodo, dadas = metodo.upper(), {k: texto(v) for k, v in (cabeceras or {}).items()}
    for clave, valor in dadas.items():
        if re.search(r"[\r\n]", clave + valor):
            raise RuntimeError(f"la cabecera '{clave}' contiene saltos de línea")
    datos = None if cuerpo is None else (cuerpo if isinstance(cuerpo, str) else a_json(cuerpo)).encode()
    if datos is not None and not any(k.lower() == "content-type" for k in dadas):
        dadas["Content-Type"] = "application/json"
    abridor = urllib.request.build_opener(_SinSeguir)
    for _ in range(21):
        pedido = urllib.request.Request(direccion, data=datos, headers=dadas, method=metodo)
        try:
            respuesta = abridor.open(pedido, timeout=segundos)
        except urllib.error.HTTPError as error:
            respuesta = error
        except (OSError, ValueError) as error:
            raise RuntimeError(str(getattr(error, "reason", error))) from None
        with respuesta:
            estado, recibidas, leido = respuesta.status, respuesta.headers, respuesta.read()
        destino = recibidas.get("location")
        if estado not in (301, 302, 303, 307, 308) or not destino:
            juntas = {}
            for clave, valor in recibidas.items():
                juntas[clave.lower()] = f"{juntas[clave.lower()]}, {valor}" if clave.lower() in juntas else valor
            return {"status": estado, "headers": juntas, "body": leido.decode("utf-8", "replace")}
        siguiente = urllib.parse.urljoin(direccion, destino)
        if (estado == 303 and metodo != "HEAD") or (estado in (301, 302) and metodo == "POST"):
            metodo, datos = "GET", None
            dadas = {k: v for k, v in dadas.items() if not k.lower().startswith("content-")}
        if urllib.parse.urlsplit(siguiente)[:2] != urllib.parse.urlsplit(direccion)[:2]:
            dadas = {k: v for k, v in dadas.items() if k.lower() in _PARA_CUALQUIERA}
        direccion = siguiente
    raise RuntimeError("demasiadas redirecciones (más de 20)")


def http_request(metodo, direccion, opciones=None):
    dadas = opciones or {}
    try:
        return _pedir(metodo, direccion, dadas.get("body"), dadas.get("headers"), dadas.get("timeout"))
    except RuntimeError as error:
        raise RuntimeError(f"http.{metodo}('{direccion}') falló: {error}") from None


def http_get(direccion, cabeceras=None):
    return http_request("get", direccion, {"headers": cabeceras})["body"]


def http_delete(direccion, cabeceras=None):
    return http_request("delete", direccion, {"headers": cabeceras})["body"]


def http_post(direccion, cuerpo, cabeceras=None):
    return http_request("post", direccion, {"body": cuerpo, "headers": cabeceras})["body"]


def http_put(direccion, cuerpo, cabeceras=None):
    return http_request("put", direccion, {"body": cuerpo, "headers": cabeceras})["body"]


def http_patch(direccion, cuerpo, cabeceras=None):
    return http_request("patch", direccion, {"body": cuerpo, "headers": cabeceras})["body"]


# ---------- Servidor web ----------


def _respuesta(estado, tipo, cuerpo):
    # La marca es una función: ningún dato que venga de fuera puede tenerla.
    return {"__web_response": _respuesta, "status": estado, "content_type": f"{tipo}; charset=utf-8", "body": cuerpo}


def web_html(cuerpo):
    return _respuesta(200, "text/html", texto(cuerpo))


def web_text(cuerpo):
    return _respuesta(200, "text/plain", cuerpo)


def web_json(valor):
    return _respuesta(200, "application/json", a_json(valor))


def web_status(estado, cuerpo=""):
    return _respuesta(estado, "text/plain", texto(cuerpo))


def web_sse(eventos):
    datos = ("data: " + re.sub(r"\r\n?|\n", "\ndata: ", texto(evento)) + "\n\n" for evento in eventos)
    return _respuesta(200, "text/event-stream", "".join(datos))


def web_file(ruta):
    datos = _con_archivo("web.file", lambda: _leer(ruta), ruta)
    tipo = mimetypes.guess_type(ruta)[0] or "application/octet-stream"
    return {**_respuesta(200, tipo, bytearray(datos)), "content_type": tipo + ("; charset=utf-8" if tipo.startswith("text/") else "")}


def web_escape(valor):
    cambios = {"&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;"}
    return re.sub("[&<>\"']", lambda letra: cambios[letra[0]], texto(valor))


def web_form(escrito):
    return dict(urllib.parse.parse_qsl(escrito, keep_blank_values=True))


def _ruta_con_datos(patron, ruta):
    """Los datos de '/usuarios/:id' en '/usuarios/7', o None si no es esa."""
    datos, partes = {}, ruta.split("/")
    esperadas = patron.split("/")
    for i, esperada in enumerate(esperadas):
        if esperada == "*":
            return {**datos, "*": urllib.parse.unquote("/".join(partes[i:]))}
        if i >= len(partes):
            return None
        if esperada.startswith(":") and partes[i]:
            datos[esperada[1:]] = urllib.parse.unquote(partes[i])
        elif esperada != partes[i] or esperada.startswith(":"):
            return None
    return datos if len(partes) == len(esperadas) else None


def _elegir_ruta(rutas, metodo, ruta):
    metodos = ["HEAD", "GET"] if metodo == "HEAD" else [metodo]
    for clave in [*(f"{m} {ruta}" for m in metodos), ruta]:
        if clave in rutas:
            return rutas[clave], {}
    for clave, hacer in rutas.items():
        suyo, _, patron = clave.partition(" ")
        if clave.startswith("/") or suyo in metodos:
            datos = _ruta_con_datos(clave if clave.startswith("/") else patron, ruta)
            if datos is not None:
                return hacer, datos
    return (rutas["*"], {}) if "*" in rutas else (None, {})


def _partes_del_formulario(tipo, cuerpo):
    """Los campos y los archivos de un formulario con archivos."""
    limite = re.search(r'boundary="?([^";]+)"?', tipo)
    if not limite:
        raise ValueError("no dice cómo se separan sus partes")
    campos, archivos = {}, []
    for parte in cuerpo.split(b"--" + limite[1].encode())[1:-1]:
        cabeza, _, datos = parte.removeprefix(b"\r\n").partition(b"\r\n\r\n")
        escrita = cabeza.decode("utf-8", "replace")
        nombre = re.search(r'[;\s]name="([^"]*)"', escrita)
        archivo = re.search(r'filename="([^"]*)"', escrita)
        clase = re.search(r"(?im)^content-type:\s*(\S+)", escrita)
        datos = datos.removesuffix(b"\r\n")
        if not nombre:
            raise ValueError("tiene una parte sin nombre")
        if not archivo:
            campos[nombre[1]] = datos.decode("utf-8", "replace")
        elif archivo[1] or datos:
            archivos.append((nombre[1], archivo[1], clase[1] if clase else "application/octet-stream", datos))
    return campos, archivos


def web_serve(puerto, rutas, opciones=None):
    """Atiende hasta que se detiene el programa. Solo desde este equipo, salvo que se diga otra cosa."""
    dadas = opciones or {}
    conocidas = ("cors", "proxy", "solo_local", "obreros", "max_mb", "direccion", "cabeceras")
    for clave in dadas:
        if clave not in conocidas:
            raise RuntimeError(f"web.serve() no tiene la opción '{clave}'. Tiene: {', '.join(conocidas)}")
    if isinstance(rutas, dict) and any(clave.startswith("WS ") for clave in rutas):
        no_disponible("una ruta WS de web.serve")
    origenes = dadas.get("cors", [])
    origenes = [texto(o) for o in (origenes if isinstance(origenes, list) else [origenes])]
    maximo, turno = dadas.get("max_mb", 10) * 1024 * 1024, threading.Lock()

    class Pedido(http.server.BaseHTTPRequestHandler):
        timeout = 30
        server_version, sys_version = "Umbrix", ""

        def log_message(self, *_):
            pass

        def contestar(self, estado, cabeceras, cuerpo):
            propias = {k.lower() for k, _ in cabeceras}
            origen = self.headers.get("origin", "")
            permitido = "*" if "*" in origenes else origen if origen in origenes else ""
            if permitido:
                cabeceras = [
                    *cabeceras, ("Access-Control-Allow-Origin", permitido),
                    ("Access-Control-Allow-Methods", "GET, POST, PUT, PATCH, DELETE, OPTIONS"),
                    ("Access-Control-Allow-Headers", "Content-Type, Authorization"), ("Vary", "Origin"),
                ]
            protegen = {
                **{"X-Content-Type-Options": "nosniff", "X-Frame-Options": "SAMEORIGIN"},
                "Referrer-Policy": "strict-origin-when-cross-origin",
                **{k: texto(v) for k, v in dadas.get("cabeceras", {}).items()},
            }
            cabeceras = [*cabeceras, *((k, v) for k, v in protegen.items() if k.lower() not in propias and v)]
            self.send_response(estado if 200 <= estado <= 599 else 500)
            for clave, valor in cabeceras:
                if re.fullmatch(r"[A-Za-z0-9_-]+", clave) and clave.lower() not in ("content-length", "connection"):
                    # Un salto de línea en un valor agregaría otra cabecera.
                    self.send_header(clave, re.sub(r"[\x00-\x1f\x7f]", "", valor))
            self.send_header("Content-Length", str(len(cuerpo)))
            self.send_header("Connection", "close")
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(cuerpo)

        def decir(self, estado, motivo):
            self.contestar(estado, [("Content-Type", "text/plain; charset=utf-8")], motivo.encode())

        def es_de_otro_sitio(self):
            origen = self.headers.get("origin")
            if origen is None or self.headers.get("sec-fetch-site") == "same-origin" or "*" in origenes or origen in origenes:
                return False
            return origen.partition("://")[2] not in (self.headers.get("host"), self.headers.get("x-forwarded-host"))

        def atender(self):
            if dadas.get("solo_local") and self.headers.get("host", "").rsplit(":", 1)[0].lower() not in ("127.0.0.1", "localhost"):
                return self.decir(403, "403 Este programa solo atiende en http://127.0.0.1 o http://localhost")
            if self.command == "OPTIONS" and self.headers.get("access-control-request-method"):
                return self.contestar(204, [], b"")
            # Un navegador envía el formulario de otra página aunque no pueda leer la respuesta.
            if self.command not in ("GET", "HEAD", "OPTIONS") and self.es_de_otro_sitio():
                return self.decir(403, "403 Petición de otro origen rechazada. Autorízalo con la opción 'cors'")
            if self.headers.get("transfer-encoding"):
                return self.decir(411, "411 Se requiere Content-Length")
            largo = self.headers.get("content-length", "0")
            if not largo.isdigit():
                return self.decir(400, "400 Content-Length inválido")
            if int(largo) > maximo:
                return self.decir(413, f"413 Cuerpo demasiado grande (máximo {maximo // 1048576} MB)")
            cuerpo = self.rfile.read(int(largo))
            ruta, _, consulta = self.path.partition("?")
            hacer, datos = _elegir_ruta(rutas, self.command, ruta) if isinstance(rutas, dict) else (rutas, {})
            if hacer is None:
                return self.decir(404, f"404 Ruta no encontrada: {self.command} {ruta}")
            cabeceras = {}
            for clave, valor in self.headers.items():
                clave = clave.lower()
                separador = "; " if clave == "cookie" else ", "
                cabeceras[clave] = f"{cabeceras[clave]}{separador}{valor}" if clave in cabeceras else valor
            galletas = (par.partition("=") for par in cabeceras.get("cookie", "").split(";") if "=" in par)
            ip = self.client_address[0]
            if dadas.get("proxy") and cabeceras.get("x-forwarded-for"):
                ip = cabeceras["x-forwarded-for"].split(",")[-1].strip()
            pedido = {
                "method": self.command, "path": ruta, "query": web_form(consulta), "params": datos, "headers": cabeceras,
                "cookies": {k.strip(): v.strip() for k, _, v in galletas}, "ip": ip, "body": "", "form": {}, "files": [],
            }
            tipo, carpeta = cabeceras.get("content-type", ""), None
            try:
                if tipo.lower().startswith("multipart/form-data"):
                    pedido["form"], archivos = _partes_del_formulario(tipo, cuerpo)
                    for i, (campo_, nombre, clase, contenido) in enumerate(archivos):
                        carpeta = carpeta or __import__("tempfile").mkdtemp(prefix="umbrix-")
                        # El nombre lo escribe quien lo envía: el archivo se llama de otra manera.
                        destino = os.path.join(carpeta, f"archivo-{i}")
                        _escribir(destino, contenido)
                        pedido["files"].append(
                            {"field": campo_, "name": nombre, "type": clase, "size": len(contenido), "path": destino}
                        )
                else:
                    pedido["body"] = cuerpo.decode("utf-8", "replace")
                    if tipo.lower().startswith("application/x-www-form-urlencoded"):
                        pedido["form"] = web_form(pedido["body"])
                self.responder(hacer, pedido)
            except ValueError as error:
                self.decir(400, f"400 El formulario {error}")
            finally:
                if carpeta:
                    shutil.rmtree(carpeta, ignore_errors=True)

        def responder(self, hacer, pedido):
            try:
                if dadas.get("obreros"):
                    dada = hacer(pedido)
                else:
                    # De a uno: el programa no espera que sus variables cambien a mitad de camino.
                    with turno:
                        dada = hacer(pedido)
            except Exception as error:
                print(f"Error de ejecución: {mensaje(error)}", file=sys.stderr)
                return self.decir(500, "500 Error interno. El detalle está en la consola del servidor.")
            if not isinstance(dada, dict) or dada.get("__web_response") is not _respuesta:
                return self.decir(200, texto(dada))
            cuerpo = dada.get("body", "")
            cabeceras = []
            for clave, valor in dada.get("headers", {}).items():
                cabeceras += [(clave, texto(uno)) for uno in (valor if isinstance(valor, list) else [valor])]
            if not any(clave.lower() == "content-type" for clave, _ in cabeceras):
                cabeceras.append(("Content-Type", dada.get("content_type", "text/plain; charset=utf-8")))
            crudo = bytes(cuerpo) if isinstance(cuerpo, (bytes, bytearray)) else texto(cuerpo).encode()
            return self.contestar(dada.get("status", 200), cabeceras, crudo)

        do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_HEAD = do_OPTIONS = atender

    direccion = dadas.get("direccion", "127.0.0.1")
    try:
        servidor = http.server.ThreadingHTTPServer((direccion, puerto), Pedido)
    except OSError as error:
        raise RuntimeError(f"No se pudo abrir el servidor en {direccion}:{puerto}: {error.strerror}") from None
    print(f"Servidor Umbrix escuchando en http://{direccion}:{puerto}", flush=True)
    with servidor:
        servidor.serve_forever()
