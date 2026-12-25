// Umbrix runtime for compiled programs. Every rule here mirrors the interpreter in
// crates/umbrix-eval: int = BigInt, float = Number, text = string, list = Array,
// map = Map, void = null. What depends on the place where the program runs is in
// `__host`: browser.js for `build --web` and node.js for `build --node`.
const __void = null;
const __MAX_DEPTH = 500;

// An error of the program. Not a JavaScript `Error`, whose stack is slow to build and which
// `??` would throw away.
class __Error { constructor(message) { this.message = message; } }
class __Shape { constructor(name, fields) { this.name = name; this.fields = fields; } }
class __Act {
  constructor(name, params, env, fn, defaults) {
    this.name = name;
    this.params = params;
    this.env = env;
    this.fn = fn;
    this.defaults = defaults;
  }
}
class __Variant {
  constructor(set, name, fields = [], values = []) {
    this.set = set;
    this.name = name;
    this.fields = fields;
    this.values = values;
  }
}
// `Figura.Circulo` before giving it its data.
class __Ctor { constructor(set, name, fields) { Object.assign(this, { set, name, fields }); } }
class __Task { constructor(run, reported) { this.run = run; this.reported = reported; } }
class __Builtin { constructor(name, fn) { this.name = name; this.fn = fn; } }
// Native module that this host lacks: its functions exist but fail when called.
class __Missing { constructor(name) { this.name = name; } }
// Binary data, which grows like a list but takes one byte each.
class __Bytes {
  constructor(data) { this.room = data; this.size = data.length; }
  get data() { return this.room.subarray(0, this.size); }
  append(more) {
    if (this.size + more.length > this.room.length) {
      const room = new Uint8Array(Math.max(64, (this.size + more.length) * 2));
      room.set(this.data);
      this.room = room;
    }
    this.room.set(more, this.size);
    this.size += more.length;
  }
  *[Symbol.iterator]() { for (let i = 0; i < this.size; i++) yield BigInt(this.room[i]); }
  slice(from) { return Array.from(this.data.subarray(from), BigInt); }
}
// The patterns of `segun` read their elements by position, like those of a list.
for (let i = 0; i < 64; i++) {
  Object.defineProperty(__Bytes.prototype, i, { get() { return i < this.size ? BigInt(this.room[i]) : undefined; } });
}

const __fail = (msg) => { throw new __Error(msg); };
const __missing = (what) => __fail(`${what} no está disponible en ${__host.name}`);
const __isNum = (v) => typeof v === "bigint" || typeof v === "number";
const __fitsInt = (v) => v === BigInt.asIntN(64, v);
// The result of an operation, if an `int` can hold it.
const __int = (v, a, op, b) => __fitsInt(v) ? v
  : __fail(`El resultado de ${op === undefined ? `-(${a})` : `${a} ${op} ${b}`} no cabe en un 'int'`);
const __float = (v) => Number(v);
const __utf8 = (s) => new TextEncoder().encode(s);
const __hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

// ---------- Scopes: each variable is stored as [value, mutable] ----------
// Most blocks declare nothing, so the map waits for the first variable.
const __scope = (parent) => ({ vars: null, parent });
const $0 = __scope(null);

function __find(env, name) {
  for (let e = env; e; e = e.parent) {
    const slot = e.vars?.get(name);
    if (slot) return slot;
  }
  return __fail(`Variable no definida '${name}'`);
}
const __get = (env, name) => __find(env, name)[0];
function __def(env, name, value, mutable) { (env.vars ??= new Map()).set(name, [value, mutable]); }
function __assign(env, name, value) {
  const slot = __find(env, name);
  if (!slot[1]) __fail(`No se puede modificar '${name}' (definida con 'fijo')`);
  slot[0] = value;
}
function __defFields(env, names, value, mutable, rest) {
  const fields = value instanceof __Shape ? value.fields : value;
  if (!(fields instanceof Map)) __fail(`No se puede desestructurar como mapa un valor de tipo '${__type(value)}'`);
  // A name that another file also uses carries a mark, which is not part of the key.
  const keys = names.map(__plain);
  names.forEach((n, i) => __def(env, n, fields.has(keys[i]) ? fields.get(keys[i]) : __void, mutable));
  if (rest) __def(env, rest, new Map([...fields].filter(([k]) => !keys.includes(k))), mutable);
}
function __defItems(env, names, value, mutable, rest) {
  if (value instanceof __Bytes) value = [...value];
  if (!Array.isArray(value)) __fail(`No se puede desestructurar como lista un valor de tipo '${__type(value)}'`);
  if (value.length < names.length) __fail(`La lista tiene ${value.length} elemento(s) y se necesitan ${names.length}`);
  names.forEach((n, i) => __def(env, n, value[i], mutable));
  if (rest) __def(env, rest, value.slice(names.length), mutable);
}
function __spread(v) {
  return Array.isArray(v) || typeof v === "string" || v instanceof __Bytes ? [...v] : __fail(`'...' aquí espera una lista, no '${__type(v)}'`);
}
function __spreadMap(v) {
  const fields = v instanceof __Shape ? v.fields : v;
  return fields instanceof Map ? [...fields] : __fail(`'...' aquí espera un mapa, no '${__type(v)}'`);
}

// Two files may declare the same name; the compiler tells them apart with a number.
const __plain = (name) => name.replace(/\ue000\d+/g, "");

// ---------- Values ----------
function __type(v) {
  if (v === null) return "void";
  if (typeof v === "bigint") return "int";
  if (typeof v === "number") return "float";
  if (typeof v === "boolean") return "bool";
  if (typeof v === "string") return "text";
  if (Array.isArray(v)) return "list";
  if (v instanceof __Bytes) return "bytes";
  if (v instanceof __Shape) return __plain(v.name);
  if (v instanceof __Variant) return __plain(v.set);
  if (v instanceof __Task) return "tarea";
  return v instanceof Map || v instanceof __Missing ? "map" : "act";
}

function __floatText(v) {
  if (Number.isNaN(v)) return "NaN";
  if (!Number.isFinite(v)) return v > 0 ? "inf" : "-inf";
  if (Object.is(v, -0)) return "-0";
  const s = String(v);
  const m = /^(-?)(\d)(?:\.(\d+))?e([+-]\d+)$/.exec(s);
  if (!m) return s;
  // Umbrix never prints exponents.
  const digits = m[2] + (m[3] || "");
  const exp = Number(m[4]);
  return m[1] + (exp < 0 ? "0." + "0".repeat(-exp - 1) + digits : digits.padEnd(exp + 1, "0"));
}

function __text(v, parents = []) {
  if (v === null || v === undefined) return "nulo";
  if (typeof v === "string") return v;
  if (typeof v === "number") return __floatText(v);
  if (typeof v !== "object") return String(v);
  if (v instanceof __Act) return `<act ${v.name}>`;
  if (v instanceof __Builtin) return `<builtin ${v.name}>`;
  if (v instanceof __Ctor) return `<act ${__plain(v.set)}.${v.name}>`;
  if (v instanceof __Missing) return `<${v.name}>`;
  if (v instanceof __Variant && !v.values.length) return v.name;
  if (v instanceof __Task) return "<tarea>";
  if (v instanceof __Bytes) {
    const start = Array.from(v.data.subarray(0, 16), (b) => b.toString(16).padStart(2, "0")).join(" ");
    return `<bytes ${v.size}${v.size ? ": " : ""}${start}${v.size > 16 ? " ..." : ""}>`;
  }
  if (parents.includes(v) || parents.length >= __MAX_DEPTH) return "...";
  // Shapes may say how they are shown.
  const own = __own(v, "text", []);
  if (own !== undefined) return __text(own, parents);
  const inside = [...parents, v];
  if (Array.isArray(v)) return `[${v.map((x) => __text(x, inside)).join(", ")}]`;
  if (v instanceof __Variant) {
    return `${v.name}(${v.values.map((x, i) => `${v.fields[i]}: ${__text(x, inside)}`).join(", ")})`;
  }
  const fields = v instanceof __Shape ? v.fields : v;
  const pairs = [...fields].map(([k, x]) => `${k}: ${__text(x, inside)}`);
  return `${v instanceof __Shape ? __plain(v.name) + " " : ""}{ ${pairs.join(", ")} }`;
}

// Shapes may say how they are shown, compared or added with methods of these names.
const __METHODS = {
  text: ["a_texto", "to_text"], format: ["con_formato", "to_format"], eq: ["igual", "equals"],
  order: ["comparar", "compare"], next: ["siguiente", "next"], neg: ["negar", "negate"],
  "+": ["mas", "plus"], "-": ["menos", "minus"], "*": ["por", "times"], "/": ["entre", "over"], "%": ["resto", "rem"],
};
function __own(v, what, args) {
  if (!(v instanceof __Shape)) return undefined;
  const methods = __shapes.get(v.name)?.methods;
  const name = methods && __METHODS[what].find((n) => methods.has(n));
  return name && __call(__method(v, name), args);
}
// `==`, which a shape may decide with `igual`.
function __ownOrder(a, b) {
  const own = __own(a, "order", [b]);
  if (own === undefined || typeof own === "bigint") return own;
  return __fail(`'comparar' debe dar 'int', no '${__type(own)}'`);
}

function __same(a, b) {
  // Between a BigInt and a Number, `==` compares the exact values.
  if (a === null || typeof a !== "object") return a === b || (__isNum(a) && __isNum(b) && a == b);
  // Values may be very deep, or contain themselves: no recursion, and no pair twice.
  const pending = [[a, b]];
  const seen = new Map();
  while (pending.length) {
    const [x, y] = pending.pop();
    const own = __own(x, "eq", [y]);
    if (own !== undefined) {
      if (typeof own !== "boolean") __fail(`'igual' debe dar 'bool', no '${__type(own)}'`);
      if (!own) return false;
      continue;
    }
    if (x === y || (__isNum(x) && __isNum(y) && x == y)) continue;
    if (x === null || typeof x !== "object" || y === null || typeof y !== "object") return false;
    if (x instanceof __Bytes || y instanceof __Bytes) {
      if (!(x instanceof __Bytes && y instanceof __Bytes) || x.size !== y.size) return false;
      for (let i = 0; i < x.size; i++) if (x.room[i] !== y.room[i]) return false;
      continue;
    }
    if (seen.get(x)?.has(y)) continue;
    if (!seen.has(x)) seen.set(x, new Set());
    seen.get(x).add(y);
    if (Array.isArray(x)) {
      if (!Array.isArray(y) || x.length !== y.length) return false;
      for (let i = x.length - 1; i >= 0; i--) pending.push([x[i], y[i]]);
    } else if (x instanceof __Variant) {
      if (!(y instanceof __Variant) || x.set !== y.set || x.name !== y.name) return false;
      for (let i = x.values.length - 1; i >= 0; i--) pending.push([x.values[i], y.values[i]]);
    } else if (x instanceof __Ctor) {
      if (!(y instanceof __Ctor) || x.set !== y.set || x.name !== y.name) return false;
    } else {
      const isShape = x instanceof __Shape;
      if (isShape !== (y instanceof __Shape) || (isShape && x.name !== y.name)) return false;
      const [p, q] = isShape ? [x.fields, y.fields] : [x, y];
      if (!(p instanceof Map) || !(q instanceof Map) || p.size !== q.size) return false;
      for (const [k, v] of p) {
        if (!q.has(k)) return false;
        pending.push([v, q.get(k)]);
      }
    }
  }
  return true;
}

// The letters of a text by position. A text without characters of two units, such as emoji,
// already has them in place.
const __letters = (s) => /[\ud800-\udbff]/.test(s) ? [...s] : s;

// Texts are compared by code point, like the interpreter, and not by UTF-16 unit: there the
// halves of an emoji (d800 to dfff) go before the characters from e000 on.
const __codeOrder = (unit) => unit >= 0xe000 ? unit - 0x800 : unit >= 0xd800 ? unit + 0x2000 : unit;
function __textOrder(a, b) {
  const shared = Math.min(a.length, b.length);
  for (let i = 0; i < shared; i++) {
    const [x, y] = [a.charCodeAt(i), b.charCodeAt(i)];
    if (x !== y) return __codeOrder(x) - __codeOrder(y);
  }
  return a.length - b.length;
}
// Both sides ready to compare with `<`, or an error.
function __sides(a, b) {
  if (__isNum(a) && __isNum(b)) return [a, b];
  if (typeof a === "string" && typeof b === "string") return [__textOrder(a, b), 0];
  const own = __ownOrder(a, b);
  return own !== undefined ? [own, 0n] : __fail(`No se pueden comparar '${__type(a)}' y '${__type(b)}'`);
}
function __less(a, b, orEqual) {
  const [x, y] = __sides(a, b);
  return orEqual ? x <= y : x < y;
}
function __more(a, b, orEqual) {
  const [x, y] = __sides(a, b);
  return orEqual ? x >= y : x > y;
}

const __VERBS = { "+": "sumar", "-": "restar", "*": "multiplicar", "/": "dividir", "%": "calcular el resto de" };
function __arith(op, a, b) {
  if (!__isNum(a) || !__isNum(b)) {
    if (op === "+" && typeof a === "string" && typeof b === "string") return a + b;
    if (op === "+" && a instanceof __Bytes && b instanceof __Bytes) return __joinBytes([a.data, b.data]);
    let own = __own(a, op, [b]);
    if (own === undefined && (op === "+" || op === "*")) own = __own(b, op, [a]);
    return own !== undefined ? own : __fail(`No se puede ${__VERBS[op]} '${__type(a)}' y '${__type(b)}'`);
  }
  const ints = typeof a === "bigint" && typeof b === "bigint";
  if (op === "/" && Number(b) === 0) __fail("División por cero");
  if (op === "%" && Number(b) === 0) __fail("Módulo por cero");
  const [x, y] = ints ? [a, b] : [Number(a), Number(b)];
  const r = op === "+" ? x + y : op === "-" ? x - y : op === "*" ? x * y : op === "/" ? x / y : x % y;
  return ints ? __int(r, a, op, b) : r;
}
const __add = (a, b) => __arith("+", a, b);

function __neg(v) {
  if (__isNum(v)) return typeof v === "bigint" ? __int(-v, v) : -v;
  const own = __own(v, "neg", []);
  return own !== undefined ? own : __fail(`Operador unario inválido para '${__type(v)}'`);
}
const __not = (v) => typeof v === "boolean" ? !v : __fail(`Operador unario inválido para '${__type(v)}'`);
const __bool = (v, op) => typeof v === "boolean" ? v : __fail(`El operador '${op}' requiere booleanos`);
const __cond = (v, what) => typeof v === "boolean" ? v
  : __fail(`La condición de '${what}' debe ser 'bool', se obtuvo '${__type(v)}'`);
const __times = (v) => typeof v === "bigint" ? v : __fail(`'bucle N' requiere un 'int', no '${__type(v)}'`);

function* __range(a, b) {
  if (typeof a !== "bigint" || typeof b !== "bigint") {
    __fail(`El rango '..' requiere enteros, se obtuvo '${__type(a)}' y '${__type(b)}'`);
  }
  for (let i = a; i < b; i++) yield i;
}
// The numbers of `inicio..fin paso n`.
function __rangeList(start, end, step = 1n, inclusive = false) {
  for (const v of [start, end, step]) {
    if (typeof v !== "bigint") __fail(`Un rango lleva números enteros, no '${__type(v)}'`);
  }
  if (step === 0n) __fail("El paso de un rango no puede ser 0");
  const last = inclusive ? end + (step > 0n ? 1n : -1n) : end;
  const out = [];
  for (let i = start; step > 0n ? i < last : i > last; i += step) out.push(i);
  return out;
}
function* __elements(shape) {
  for (;;) {
    const v = __own(shape, "next", []);
    if (v === null) return;
    yield v;
  }
}
function __iter(v) {
  if (Array.isArray(v) || typeof v === "string" || v instanceof __Bytes) return [...v];
  if (v instanceof __Shape && __METHODS.next.some((n) => __shapes.get(v.name)?.methods.has(n))) return __elements(v);
  return v instanceof Map ? [...v.keys()] : __fail(`No se puede iterar sobre '${__type(v)}'`);
}
function __pairs(v) {
  if (Array.isArray(v) || typeof v === "string" || v instanceof __Bytes) return [...v].map((x, i) => [BigInt(i), x]);
  const fields = v instanceof __Shape ? v.fields : v;
  return fields instanceof Map ? [...fields]
    : __fail(`'bucle clave, valor en' recorre mapas, listas y textos, no '${__type(v)}'`);
}

// ---------- Patterns of `segun` ----------
const __bind = (env, name, value) => { __def(env, name, value, false); return true; };
const __is = (v, expected) => expected instanceof __Ctor && v instanceof __Variant
  ? v.set === expected.set && v.name === expected.name : __same(v, expected);
const __within = (v, from, to, withEnd) => __isNum(v) && v >= from && (withEnd ? v <= to : v < to);
function __isVariant(v, option, count) {
  if (!(option instanceof __Ctor || option instanceof __Variant)) __fail(`Esto es '${__type(option)}', no una opción`);
  if (option.fields.length !== count) {
    __fail(`La opción '${option.set}.${option.name}' lleva ${option.fields.length} dato(s), no ${count}`);
  }
  return v instanceof __Variant && v.set === option.set && v.name === option.name;
}
function __isList(v, count, more) {
  const size = Array.isArray(v) ? v.length : v instanceof __Bytes ? v.size : -1;
  return more ? size >= count : size === count;
}
function __hasKeys(v, keys) {
  const fields = v instanceof __Shape ? v.fields : v;
  return fields instanceof Map && keys.every((k) => fields.has(k));
}
const __noCase = (v) => __fail(`Ningún caso de 'segun' coincide con '${__text(v)}'`);

// ---------- Fields and indexes ----------
const __shapes = new Map();
const __contracts = new Map();
function __shape(name, fields, own, contracts) {
  const methods = new Map(Object.entries(own));
  for (const c of contracts) {
    const provided = __contracts.get(c) ?? __fail(`El contrato '${c}' no está declarado`);
    for (const [n, m] of Object.entries(provided)) if (!methods.has(n)) methods.set(n, m);
  }
  __shapes.set(name, { fields, methods });
}
function __options(set, variants) {
  return new Map(variants.map(([name, fields]) => [
    name, fields.length ? new __Ctor(set, name, fields) : new __Variant(set, name),
  ]));
}
function __construct(ctor, args, given) {
  const required = ctor.fields.filter((f) => f.length === 1).length;
  const total = ctor.fields.length;
  if (!given && (args.length < required || args.length > total)) {
    const expected = required === total ? total : `entre ${required} y ${total}`;
    __fail(`La opción '${ctor.set}.${ctor.name}' lleva ${expected} dato(s), pero recibió ${args.length}`);
  }
  const values = ctor.fields.map(([, byDefault], i) => (given ? given[i] : i < args.length) ? args[i] : byDefault());
  return new __Variant(ctor.set, ctor.name, ctor.fields.map(([n]) => n), values);
}
// Declared fields go first and in their order; the missing ones take their default value.
function __newShape(name, given) {
  const fields = new Map();
  for (const [field, defaultValue] of __shapes.get(name)?.fields ?? []) {
    if (given.has(field)) fields.set(field, given.get(field));
    else if (defaultValue) fields.set(field, defaultValue());
  }
  given.forEach((v, k) => fields.set(k, v));
  return new __Shape(name, fields);
}

function __field(obj, name) {
  if (obj instanceof __Missing) {
    return new __Builtin(`${obj.name}.${name}`, () => __missing(`${obj.name}.${name}()`));
  }
  if (obj instanceof Map) {
    if (obj.has(name)) return obj.get(name);
    return obj.native ? __missing(`${obj.native}.${name}()`) : __fail(`El mapa no contiene la clave '${name}'`);
  }
  if (obj === null) return __fail(`No se puede leer el campo '${name}' de 'nulo'`);
  if (obj instanceof __Variant) {
    const i = obj.fields.indexOf(name);
    return i >= 0 ? obj.values[i] : __fail(`La opción '${obj.name}' no lleva el dato '${name}'`);
  }
  if (!(obj instanceof __Shape)) return __fail(`No se puede leer el campo '${name}' en '${__type(obj)}'`);
  if (obj.fields.has(name)) return obj.fields.get(name);
  return __method(obj, name) ?? __fail(`La estructura '${obj.name}' no tiene el campo ni método '${name}'`);
}
// A method with its `self` in place.
function __method(shape, name) {
  const method = __shapes.get(shape.name)?.methods.get(name);
  if (!method) return undefined;
  const scope = __scope($0);
  __def(scope, "self", shape, false);
  return method(scope);
}
function __optional(obj, name) {
  if (obj === null || (obj instanceof Map && !obj.has(name))) return __void;
  return __field(obj, name);
}

function __setField(value, obj, name) {
  const fields = obj instanceof __Shape ? obj.fields : obj;
  if (!(fields instanceof Map)) __fail(`No se puede asignar el campo '${name}' en '${__type(obj)}'`);
  fields.set(name, value);
}

function __position(index, length) {
  if (typeof index !== "bigint") __fail(`El índice debe ser 'int', no '${__type(index)}'`);
  if (index < 0n || index >= BigInt(length)) __fail(`Índice ${index} fuera de rango (longitud ${length})`);
  return Number(index);
}
const __key = (k) => typeof k === "string" ? k : __fail(`La clave del mapa debe ser 'text', no '${__type(k)}'`);

function __index(obj, index) {
  if (obj instanceof Map) {
    return obj.has(__key(index)) ? obj.get(index) : __fail(`Clave '${index}' no encontrada en el mapa`);
  }
  if (obj instanceof __Shape) {
    return obj.fields.has(__key(index)) ? obj.fields.get(index)
      : __fail(`La estructura '${obj.name}' no tiene el campo '${index}'`);
  }
  if (obj instanceof __Bytes) return BigInt(obj.room[__position(index, obj.size)]);
  const items = typeof obj === "string" ? __letters(obj) : obj;
  if (typeof items !== "string" && !Array.isArray(items)) __fail(`No se puede indexar '${__type(obj)}'`);
  return items[__position(index, items.length)];
}

function __setIndex(value, obj, index) {
  if (obj instanceof Map) obj.set(__key(index), value);
  else if (obj instanceof __Shape) obj.fields.set(__key(index), value);
  else if (Array.isArray(obj)) obj[__position(index, obj.length)] = value;
  else if (obj instanceof __Bytes) obj.room[__position(index, obj.size)] = __byte(value);
  else __fail(`No se puede asignar por índice a '${__type(obj)}'`);
}

// ---------- Calls ----------
const __act = (name, params, env, fn, defaults = []) => new __Act(name, params, env, fn, defaults);

function __call(f, args, given) {
  if (f instanceof __Builtin) {
    const r = f.fn(...args);
    return r === undefined ? __void : r;
  }
  if (f instanceof __Ctor) return __construct(f, args, given);
  if (!(f instanceof __Act)) __fail(`No se puede invocar un valor de tipo '${__type(f)}'`);
  const total = f.params.length;
  const required = total - f.defaults.length;
  if (!given && (args.length < required || args.length > total)) {
    const expected = required === total ? total : `entre ${required} y ${total}`;
    __fail(`La acción '${f.name}' esperaba ${expected} argumento(s), pero recibió ${args.length}`);
  }
  const scope = __scope(f.env);
  f.params.forEach((p, i) => {
    __def(scope, p, (given ? given[i] : i < args.length) ? args[i] : f.defaults[i - required](scope), false);
  });
  const r = f.fn(scope);
  return r === undefined ? __void : r;
}
function __callNamed(f, args, named) {
  if (f instanceof __Builtin) __fail(`'${f.name}' no admite argumentos por nombre; escríbelos en orden`);
  const isCtor = f instanceof __Ctor;
  if (!isCtor && !(f instanceof __Act)) __fail(`No se puede invocar un valor de tipo '${__type(f)}'`);
  const names = isCtor ? f.fields.map(([n]) => n) : f.params;
  const label = isCtor ? `La opción '${f.set}.${f.name}'` : `La acción '${f.name}'`;
  const required = isCtor ? names.filter((_, i) => f.fields[i].length === 1).length : names.length - f.defaults.length;
  const optional = (i) => isCtor ? f.fields[i].length > 1 : i >= required;
  if (args.length > names.length) __fail(`${label} recibe ${names.length} argumento(s)`);
  const given = names.map((_, i) => i < args.length);
  const all = [...args];
  for (const [name, value] of named) {
    const i = names.indexOf(name);
    if (i < 0) __fail(`${label} no tiene un parámetro '${name}'`);
    if (given[i]) __fail(`${label} recibe '${name}' dos veces`);
    given[i] = true;
    all[i] = value;
  }
  const missing = given.findIndex((g, i) => !g && !optional(i));
  if (missing >= 0) __fail(`${label} necesita el argumento '${names[missing]}'`);
  return __call(f, all, given);
}

const __message = (e) => e instanceof RangeError ? "Recursión demasiado profunda" : __plain(e.message);
function __rescue(attempt, fallback) {
  let value;
  try { value = attempt(); } catch { return fallback(); }
  return value === null ? fallback() : value;
}

// ---------- spawn: runs when someone waits for it, or after the main program ----------
const __tasks = [];
const __shared = [__Builtin, __Missing, __Ctor, __Task];
function __copy(v, seen) {
  if (v === null || typeof v !== "object" || __shared.some((c) => v instanceof c)) return v;
  if (seen.has(v)) return seen.get(v);
  const make = (copy, fill) => { seen.set(v, copy); fill(copy); return copy; };
  if (v instanceof __Bytes) return make(new __Bytes(v.data.slice()), () => {});
  if (Array.isArray(v)) return make([], (c) => v.forEach((x) => c.push(__copy(x, seen))));
  if (v.native) return v;
  if (v instanceof Map) return make(new Map(), (c) => v.forEach((x, k) => c.set(k, __copy(x, seen))));
  if (v instanceof __Shape) return make(new __Shape(v.name, null), (c) => { c.fields = __copy(v.fields, seen); });
  if (v instanceof __Variant) {
    return make(new __Variant(v.set, v.name, v.fields), (c) => { c.values = v.values.map((x) => __copy(x, seen)); });
  }
  if (v instanceof __Act) {
    return make(new __Act(v.name, v.params, null, v.fn, v.defaults), (c) => { c.env = __copy(v.env, seen); });
  }
  return make(__scope(null), (c) => {
    c.parent = __copy(v.parent, seen);
    v.vars?.forEach(([x, mutable], k) => __def(c, k, __copy(x, seen), mutable));
  });
}
function __spawn(env, body, reported) {
  // The task works on its own copy of the variables, taken at this moment.
  const scope = __scope(__copy(env, new Map()));
  const task = new __Task(() => body(scope), reported);
  __tasks.push(task);
  return task;
}
function __finish(task) {
  if (task.run) {
    const run = task.run;
    task.run = null;
    try { task.value = run() ?? __void; } catch (e) {
      task.error = e;
      if (task.reported) __showError("[paralelo] Error de ejecución", e);
    }
  }
  return task;
}
function __wait(v) {
  if (Array.isArray(v)) return v.map(__wait);
  if (!(v instanceof __Task)) __fail(`esperar() necesita una tarea creada con 'paralelo', no '${__type(v)}'`);
  __finish(v).reported = true;
  if (v.error) throw v.error;
  return __copy(v.value, new Map());
}

// ---------- JSON (keeps int and float apart, which JSON.parse does not) ----------
function __jsonText(v, parents = []) {
  if (typeof v === "string") return JSON.stringify(v);
  if (typeof v === "number") return Number.isFinite(v) ? __floatText(v) : "null";
  if (typeof v === "bigint" || typeof v === "boolean") return String(v);
  if (v instanceof __Variant && !v.values.length) return JSON.stringify(v.name);
  if (v === null || [__Act, __Task, __Builtin, __Ctor, __Missing].some((c) => v instanceof c)) return "null";
  if (parents.includes(v)) __fail("No se puede convertir a JSON un valor que se contiene a sí mismo");
  if (parents.length >= __MAX_DEPTH) __fail("No se puede convertir a JSON: demasiados niveles anidados");
  if (v instanceof __Bytes) return `[${v.data.join(",")}]`;
  const inside = [...parents, v];
  if (Array.isArray(v)) return `[${v.map((x) => __jsonText(x, inside)).join(",")}]`;
  const fields = v instanceof __Shape ? v.fields
    : v instanceof __Variant ? [["tipo", v.name], ...v.fields.map((n, i) => [n, v.values[i]])] : v;
  return `{${[...fields].map(([k, x]) => `${JSON.stringify(k)}:${__jsonText(x, inside)}`).join(",")}}`;
}

function __jsonParse(src) {
  const token = /\s*(?:([[\]{},:])|("(?:[^"\\]|\\.)*")|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)|(true|false|null))\s*/sy;
  const bad = () => __fail("JSON inválido");
  let current = null;
  const next = () => {
    if (token.lastIndex >= src.length) { current = null; return; }
    current = token.exec(src) || bad();
  };
  const take = (p) => { if (current?.[1] !== p) bad(); next(); };
  const text = () => {
    let s;
    try { s = JSON.parse(current[2]); } catch { bad(); }
    next();
    return s;
  };
  const items = (close, read) => {
    next();
    if (current?.[1] !== close) {
      for (;;) {
        read();
        if (current?.[1] !== ",") break;
        next();
      }
    }
    take(close);
  };
  const value = (depth) => {
    if (!current || depth > __MAX_DEPTH) bad();
    if (current[1] === "[") {
      const out = [];
      items("]", () => out.push(value(depth + 1)));
      return out;
    }
    if (current[1] === "{") {
      const out = new Map();
      items("}", () => {
        if (!current?.[2]) bad();
        const key = text();
        take(":");
        out.set(key, value(depth + 1));
      });
      return out;
    }
    if (current[2]) return text();
    let v;
    if (current[3]) {
      const big = /^-?\d+$/.test(current[3]) ? BigInt(current[3]) : null;
      v = big !== null && __fitsInt(big) ? big : Number(current[3]);
    } else if (current[4]) {
      v = { true: true, false: false, null: __void }[current[4]];
    } else bad();
    next();
    return v;
  };
  next();
  const result = value(0);
  return current ? bad() : result;
}

// ---------- SHA-256 (the browser's own version is asynchronous) ----------
function __sha256(bytes) {
  const primes = [];
  for (let n = 2; primes.length < 64; n++) if (primes.every((p) => n % p)) primes.push(n);
  const frac = (x) => ((x - Math.floor(x)) * 2 ** 32) | 0;
  const h = primes.slice(0, 8).map((p) => frac(Math.sqrt(p)));
  const k = primes.map((p) => frac(Math.cbrt(p)));
  const rot = (x, n) => (x >>> n) | (x << (32 - n));
  const data = new Uint8Array((((bytes.length + 8) >> 6) + 1) * 64);
  data.set(bytes);
  data[bytes.length] = 0x80;
  const view = new DataView(data.buffer);
  view.setUint32(data.length - 8, Math.floor(bytes.length / 2 ** 29));
  view.setUint32(data.length - 4, bytes.length << 3);
  const w = new Int32Array(64);
  for (let at = 0; at < data.length; at += 64) {
    for (let i = 0; i < 16; i++) w[i] = view.getInt32(at + i * 4);
    for (let i = 16; i < 64; i++) {
      const a = w[i - 15], b = w[i - 2];
      w[i] = w[i - 16] + w[i - 7] + (rot(a, 7) ^ rot(a, 18) ^ (a >>> 3)) + (rot(b, 17) ^ rot(b, 19) ^ (b >>> 10));
    }
    const s = [...h];
    for (let i = 0; i < 64; i++) {
      const t1 = (s[7] + (rot(s[4], 6) ^ rot(s[4], 11) ^ rot(s[4], 25)) + ((s[4] & s[5]) ^ (~s[4] & s[6])) + k[i] + w[i]) | 0;
      const t2 = ((rot(s[0], 2) ^ rot(s[0], 13) ^ rot(s[0], 22)) + ((s[0] & s[1]) ^ (s[0] & s[2]) ^ (s[1] & s[2]))) | 0;
      s.pop();
      s.unshift((t1 + t2) | 0);
      s[4] = (s[4] + t1) | 0;
    }
    s.forEach((x, i) => { h[i] = (h[i] + x) | 0; });
  }
  return h.map((x) => (x >>> 0).toString(16).padStart(8, "0")).join("");
}

// ---------- Output ----------
let __pending = "";
function __flush() {
  if (__pending) __host.write(__pending);
  __pending = "";
}
function __write(s) {
  __pending += s;
  if (__host.eager || __pending.length > 65536) __flush();
}
const __say = (v) => __write(__text(v) + "\n");
function __showError(prefix, e) {
  __flush();
  __host.error(`${prefix}: ${__message(e)}\n`, e);
}
// Runs the tasks nobody waited for and shows what is pending.
function __settle() {
  while (__tasks.length) {
    const task = __finish(__tasks.shift());
    if (task.error && !task.reported) __showError("[paralelo] Error de ejecución", task.error);
  }
  __flush();
}
async function __run(main, resources) {
  if (__host.relaunch?.()) return;
  if (resources) __host.resources = new Map(resources);
  let failed = false;
  try { await main(); } catch (e) {
    failed = true;
    __showError("Error de ejecución", e);
  }
  __settle();
  __host.end?.(failed);
}

// ---------- Native library ----------
function __want(v, type, fn) {
  if (__type(v) === type) return v;
  // Bytes are read as the list of their numbers.
  if (type === "list" && v instanceof __Bytes) return [...v];
  return __fail(`${fn}() requiere '${type}', no '${__type(v)}'`);
}
const __num = (v, fn) => __isNum(v) ? Number(v) : __fail(`${fn}() requiere un número`);
const __toInt = (v) => v >= -(2 ** 63) && v < 2 ** 63 ? BigInt(Math.trunc(v))
  : __fail(`${__floatText(v)} no cabe en un 'int'`);
// Rounding leaves an `int` as it is.
const __round = (name, f) => (x) => typeof x === "bigint" ? x : __toInt(f(__num(x, name)));

// Formats of `{x:.2}`, as in umbrix-ast/src/format.rs.
function __format(v, spec) {
  const m = /^([<>^]?)(\d*)(miles)?(?:\.(\d+))?([%xb]?)$/.exec(__want(spec, "text", "formatear"));
  const [, align, digits, thousands, decimals, style] = m ?? __fail(`Formato desconocido '${spec}'`);
  const radix = style === "x" || style === "b";
  if (spec === "" || digits > 1000 || decimals > 100 || (radix && (thousands || decimals))) {
    __fail(`Formato desconocido '${spec}'`);
  }
  const pad = (text, toLeft) => {
    const missing = Number(digits) - [...text].length;
    if (missing <= 0) return text;
    if (digits.length > 1 && digits[0] === "0") {
      return text[0] === "-" ? "-" + "0".repeat(missing) + text.slice(1) : "0".repeat(missing) + text;
    }
    const left = align === "^" ? Math.floor(missing / 2) : align === ">" || (align === "" && toLeft) ? missing : 0;
    return " ".repeat(left) + text + " ".repeat(missing - left);
  };
  if (!__isNum(v)) {
    const own = __own(v, "format", [spec]);
    return own !== undefined ? __text(own) : pad(__text(v), false);
  }
  const int = typeof v === "bigint" && style !== "%";
  if (int && style === "x") return pad(BigInt.asUintN(64, v).toString(16), true);
  if (int && style === "b") return pad(BigInt.asUintN(64, v).toString(2), true);
  const n = Number(v) * (style === "%" ? 100 : 1);
  let text;
  if (int) text = String(v) + (Number(decimals) > 0 ? "." + "0".repeat(Number(decimals)) : "");
  else if (!Number.isFinite(n)) text = __floatText(n);
  else if (decimals !== undefined) text = __fixed(n, Number(decimals));
  else text = style === "%" ? __fixed(n, 10).replace(/\.?0+$/, "") : __floatText(n);
  if (thousands && !/[a-z]/i.test(text)) {
    const [, sign, whole, , fraction = ""] = /^(-?)(\d+)(\.(\d+))?$/.exec(text);
    text = sign + whole.replace(/\B(?=(\d{3})+$)/g, ".") + (fraction && "," + fraction);
  }
  return pad(text + (style === "%" ? "%" : ""), true);
}
// Exact decimal digits, rounding halves to even like Rust does.
function __fixed(n, decimals) {
  const view = new DataView(new ArrayBuffer(8));
  view.setFloat64(0, Math.abs(n));
  const bits = view.getBigUint64(0);
  const exponent = Number(bits >> 52n);
  const mantissa = (bits & (2n ** 52n - 1n)) | (exponent ? 2n ** 52n : 0n);
  const shift = (exponent || 1) - 1075;
  const scaled = mantissa * 10n ** BigInt(decimals) * (shift > 0 ? 2n ** BigInt(shift) : 1n);
  const unit = shift < 0 ? 2n ** BigInt(-shift) : 1n;
  let q = scaled / unit;
  const twice = (scaled % unit) * 2n;
  if (twice > unit || (twice === unit && q % 2n === 1n)) q++;
  const digits = String(q).padStart(decimals + 1, "0");
  const whole = digits.slice(0, digits.length - decimals);
  const sign = n < 0 || Object.is(n, -0) ? "-" : "";
  return sign + whole + (decimals ? "." + digits.slice(-decimals) : "");
}
const __escapeHtml = (s) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const __random = (n) => crypto.getRandomValues(new Uint8Array(n));
// The mark of an answer is a function: data that comes from outside can never have it.
const __responseMark = new __Builtin("web.status", (...args) => __modules.web.status(...args));
const __response = (status, type, body) => new Map([
  ["__web_response", __responseMark], ["status", status], ["content_type", `${type}; charset=utf-8`], ["body", body],
]);

// Dates are handled as in datetime.rs: milliseconds in UTC, local only for reading.
const __MONTHS = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
const __WEEKDAYS = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
const __pad = (n, size = 2) => String(n).padStart(size, "0");
function __utcMs([y, mo, d, h = 0, mi = 0, s = 0]) {
  const date = new Date(0);
  date.setUTCFullYear(y, mo - 1, d);
  date.setUTCHours(h, mi, s);
  return date.getTime();
}
function __dateParts(ms, utc) {
  const d = new Date(Math.floor(Number(ms) / 1000) * 1000);
  const get = (part) => d[`get${utc ? "UTC" : ""}${part}`]();
  return {
    y: get("FullYear"), mo: get("Month") + 1, d: get("Date"),
    h: get("Hours"), mi: get("Minutes"), s: get("Seconds"), wd: ((get("Day") + 6) % 7) + 1,
  };
}
function __dateMs(fields, utc) {
  const [y, mo, d, h = 0, mi = 0, s = 0] = fields;
  const back = __dateParts(__utcMs(fields), true);
  if (y > 9999 || y < -9999 || back.y !== y || back.mo !== mo || back.d !== d || back.h !== h || back.mi !== mi || back.s !== s) {
    __fail(`Fecha u hora inexistente: ${__pad(y, 4)}-${__pad(mo)}-${__pad(d)} ${__pad(h)}:${__pad(mi)}:${__pad(s)}`);
  }
  if (utc) return __utcMs(fields);
  const local = new Date(0);
  local.setFullYear(y, mo - 1, d);
  local.setHours(h, mi, s, 0);
  return local.getTime();
}
function __dateText(ms, pattern, utc) {
  const p = __dateParts(ms, utc);
  const fields = {
    YYYY: __pad(p.y, 4), AAAA: __pad(p.y, 4), MMMM: __MONTHS[p.mo - 1], MM: __pad(p.mo), DD: __pad(p.d),
    dddd: __WEEKDAYS[p.wd - 1], HH: __pad(p.h), mm: __pad(p.mi), ss: __pad(p.s),
  };
  return pattern.replace(/YYYY|AAAA|MMMM|MM|DD|dddd|HH|mm|ss/g, (mark) => fields[mark]);
}
function __dateRead(text) {
  const m = /^(?:(\d{1,4})-(\d{1,4})-(\d{1,4})|(\d{1,4})\/(\d{1,4})\/(\d{1,4}))(?:[T ]\s*(?:(\d{1,4}):(\d{1,4})(?::(\d{1,4})(?:\.(\d+))?)?)?(?:([Zz])|([+-])(\d{1,4}):(\d{1,4}))?)?$/.exec(text.trim());
  if (!m) return __fail(`No se pudo leer la fecha '${text}' (usa AAAA-MM-DD HH:mm:ss)`);
  const date = (m[1] !== undefined ? [m[1], m[2], m[3]] : [m[6], m[5], m[4]]).map(Number);
  const fields = [...date, Number(m[7] ?? 0), Number(m[8] ?? 0), Number(m[9] ?? 0)];
  const zoned = m[11] !== undefined || m[12] !== undefined;
  const offset = m[12] === undefined ? 0 : (m[12] === "-" ? -1 : 1) * (Number(m[13]) * 60 + Number(m[14])) * 60000;
  return BigInt(__dateMs(fields, zoned) - offset + Number((m[10] ?? "").padEnd(3, "0").slice(0, 3)));
}

// Dictionary order: ignores case and accents, with the ñ right after the n.
const __collate = (s) => s.toLowerCase().replace(/[áàäâãéèëêíìïîóòöôõúùüûçñ]/g, (c) => ({
  á: "a", à: "a", ä: "a", â: "a", ã: "a", é: "e", è: "e", ë: "e", ê: "e", í: "i", ì: "i", ï: "i", î: "i",
  ó: "o", ò: "o", ö: "o", ô: "o", õ: "o", ú: "u", ù: "u", ü: "u", û: "u", ç: "c", ñ: "n~",
})[c]);
function __order(a, b) {
  if (typeof a === "boolean" && typeof b === "boolean") return Number(a) - Number(b);
  if (typeof a === "string" && typeof b === "string") {
    return __textOrder(__collate(a), __collate(b)) || __textOrder(a, b);
  }
  if (__isNum(a) && __isNum(b)) return a < b ? -1 : a > b ? 1 : 0;
  const own = __ownOrder(a, b);
  if (own !== undefined) return Number(own);
  return __fail(`No se pueden ordenar juntos '${__type(a)}' y '${__type(b)}'`);
}
const __sorted = (keyed) => keyed.sort((a, b) => __order(a[0], b[0])).map((pair) => pair[1]);
const __fields = (v) => v instanceof Map ? v : v instanceof __Shape ? v.fields
  : __fail(`Se esperaba un mapa, no '${__type(v)}'`);
function __cut(v, start, end) {
  if (v instanceof __Bytes) return new __Bytes(Uint8Array.from(__cut([...v.data], start, end)));
  if (typeof v !== "string" && !Array.isArray(v)) __fail(`cortar() necesita un texto o una lista, no '${__type(v)}'`);
  const items = typeof v === "string" ? __letters(v) : v;
  const at = (n) => Number(n < 0n ? (n + BigInt(items.length) < 0n ? 0n : n + BigInt(items.length)) : n);
  const from = at(__want(start, "int", "cortar"));
  const cut = items.slice(from, end === undefined ? items.length : Math.max(from, at(__want(end, "int", "cortar"))));
  return typeof v === "string" && typeof cut !== "string" ? cut.join("") : cut;
}
function __csv(text, separator = ",") {
  if ([...separator].length !== 1 || separator === '"' || separator === "\n") __fail("El separador debe ser un solo carácter");
  const s = [...text.replace(/^\ufeff/, "")];
  const rows = [];
  let row = [], cell = "", quoted = false;
  const finish = () => { row.push(quoted ? cell : cell.trim()); cell = ""; quoted = false; };
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === '"' && !quoted && cell.trim() === "") {
      quoted = true;
      cell = "";
      for (i++; i < s.length; i++) {
        if (s[i] !== '"') cell += s[i];
        else if (s[i + 1] === '"') { cell += '"'; i++; } else break;
      }
    } else if (c === separator) finish();
    else if (c === "\n") {
      const blank = !row.length && !quoted && cell.trim() === "";
      finish();
      if (!blank) rows.push(row);
      row = [];
    } else if (!quoted || c.trim() !== "") cell += c;
  }
  if (row.length || quoted || cell.trim() !== "") { finish(); rows.push(row); }
  return rows;
}
// Writes a pattern of native_regex.rs the way JavaScript reads it: there \w and \b also know
// the letters with accents, and a sign without a special meaning may be escaped or not.
function __regex(pattern) {
  const bad = (why) => __fail(`Expresión regular inválida '${pattern}': ${why}`);
  const word = "\\p{Alphabetic}\\p{N}_";
  const plain = (c) => /[\^$\\.*+?()[\]{}|/]/.test(c) ? `\\${c}` : c;
  const options = /^\(\?([ims]+)\)/.exec(pattern);
  const chars = [...pattern.slice(options ? options[0].length : 0)];
  let out = "", inside = false;
  for (let i = 0; i < chars.length; i++) {
    const c = chars[i];
    if (c === "\\") {
      const e = chars[++i] ?? bad("sobra '\\' al final");
      if (e === "w") out += inside ? word : `[${word}]`;
      else if (e === "W") out += inside ? bad("\\W no va dentro de una clase en el navegador") : `[^${word}]`;
      else if (e === "b") out += inside ? bad("\\b no va dentro de una clase") : `(?:(?<=[${word}])(?![${word}])|(?<![${word}])(?=[${word}]))`;
      else if (e === "B") out += `(?:(?<=[${word}])(?=[${word}])|(?<![${word}])(?![${word}]))`;
      else if (/[1-9]/.test(e)) bad(`no se admiten referencias a grupos como \\${e}`);
      else if (/[dDsSnrt]/.test(e)) out += `\\${e}`;
      else if (/[a-z0-9]/i.test(e)) bad(`escape desconocido '\\${e}'`);
      else out += inside && e === "-" ? "\\-" : plain(e);
    } else if (inside) {
      inside = c !== "]";
      out += inside ? (c === "-" ? c : plain(c)) : c;
    } else if (c === "[") {
      inside = true;
      out += c;
      if (chars[i + 1] === "^") out += chars[++i];
      if (chars[i + 1] === "]") bad("una clase '[]' no puede estar vacía");
    } else if (c === "(" && chars[i + 1] === "?") {
      const group = /^\(\?(?::|P?<(?![=!]))/.exec(chars.slice(i, i + 4).join("")) ?? bad("no se admiten condiciones como (?=...)");
      out += group[0].replace("P", "");
      i += group[0].length - 1;
    } else if (c === "{") {
      const count = /^\{\d+(,\d*)?\}/.exec(chars.slice(i, i + 20).join(""));
      out += count ? count[0] : "\\{";
      i += count ? count[0].length - 1 : 0;
    } else out += c === "]" || c === "}" ? `\\${c}` : c;
  }
  try { return new RegExp(out, `gu${options?.[1] ?? ""}`); } catch (e) { return bad(e.message); }
}
function __regexMatch(m) {
  const start = [...m.input.slice(0, m.index)].length;
  const text = (g) => g ?? __void;
  return new Map([
    ["texto", m[0]], ["inicio", BigInt(start)], ["fin", BigInt(start + [...m[0]].length)],
    ["grupos", m.slice(1).map(text)],
    ["nombres", new Map(Object.entries(m.groups ?? {}).map(([k, g]) => [k, text(g)]))],
  ]);
}

// ---------- Binary data ----------
const __byte = (v) => typeof v !== "bigint" ? __fail(`Un byte es un 'int', no '${__type(v)}'`)
  : v >= 0n && v <= 255n ? Number(v) : __fail(`Un byte va de 0 a 255, no ${v}`);
const __newBytes = (data) => new __Bytes(data instanceof Uint8Array ? data : Uint8Array.from(data));
function __joinBytes(parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return new __Bytes(out);
}
function __seen(v, fn) {
  if (v instanceof __Bytes) return v.data;
  if (Array.isArray(v)) return Uint8Array.from(v, __byte);
  return typeof v === "string"
    ? __fail(`${fn}() espera bytes, no un texto: conviértelo con bytes.de_texto(texto)`)
    : __fail(`${fn}() espera bytes, no '${__type(v)}'`);
}
const __loose = (v, fn) => typeof v === "string" ? __utf8(v) : __seen(v, fn);
function __findIn(data, what, from = 0) {
  for (let i = from; i + what.length <= data.length; i++) {
    let n = 0;
    while (n < what.length && data[i + n] === what[n]) n++;
    if (n === what.length) return i;
  }
  return -1;
}
function __findBytes(v, x) {
  if (typeof x === "bigint") return v.data.indexOf(Number(x));
  return x instanceof __Bytes ? __findIn(v.data, x.data)
    : __fail(`posicion() busca en una lista o un texto dentro de otro, no '${__type(x)}' en 'bytes'`);
}

// What Windows-1252 has from 0x80 to 0x9f; the rest is Latin-1.
const __CP1252 = "€\x81‚ƒ„…†‡ˆ‰Š‹Œ\x8dŽ\x8f\x90‘’“”•–—˜™š›œ\x9džŸ";
function __encodingOf(name) {
  const known = {
    utf8: "utf-8", ascii: "utf-8", usascii: "utf-8", utf16: "utf-16", utf16le: "utf-16le", utf16be: "utf-16be", latin1: "latin-1", iso88591: "latin-1",
    windows1252: "windows-1252", cp1252: "windows-1252", ansi: "windows-1252",
  }[name.toLowerCase().replace(/[-_ ]/g, "")];
  return known ?? __fail(`Codificación desconocida '${name}': usa "utf-8", "utf-16", "utf-16le", "utf-16be", "latin-1" o "windows-1252"`);
}
function __encode(text, name = "utf-8") {
  const kind = __encodingOf(__want(name, "text", "bytes.de_texto"));
  if (kind === "utf-8") return __utf8(text);
  if (kind.startsWith("utf-16")) {
    const s = kind === "utf-16" ? "\ufeff" + text : text;
    const out = new DataView(new ArrayBuffer(s.length * 2));
    for (let i = 0; i < s.length; i++) out.setUint16(i * 2, s.charCodeAt(i), kind !== "utf-16be");
    return new Uint8Array(out.buffer);
  }
  return Uint8Array.from([...text], (c) => {
    const special = kind === "windows-1252" ? __CP1252.indexOf(c) : -1;
    if (special >= 0 && c.charCodeAt(0) > 0x9f) return 0x80 + special;
    const n = c.codePointAt(0);
    return n < 256 && !(kind === "windows-1252" && n >= 0x80 && n < 0xa0) ? n
      : __fail(`La letra '${c}' no existe en ${name}: usa "utf-8"`);
  });
}
function __decode(data, name = "utf-8") {
  const kind = __encodingOf(__want(name, "text", "bytes.a_texto"));
  if (kind === "utf-8") {
    try { return new TextDecoder("utf-8", { fatal: true }).decode(data); } catch {
      // Letter by letter, to say where it goes wrong.
      let good = 0;
      const read = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
      for (;;) {
        const b = data[good];
        const size = b < 0x80 ? 1 : b < 0xe0 ? 2 : b < 0xf0 ? 3 : 4;
        try { read.decode(data.subarray(good, good + size)); good += size; } catch { break; }
      }
      return __fail(`Estos bytes no son texto UTF-8 (falla en la posición ${good}). Mira cuál es con bytes.codificacion(datos)`);
    }
  }
  if (kind.startsWith("utf-16")) {
    let big = kind === "utf-16be";
    const mark = kind === "utf-16";
    if (data[0] === 0xfe && data[1] === 0xff && (big || mark)) { big = true; data = data.subarray(2); }
    else if (data[0] === 0xff && data[1] === 0xfe && !big) data = data.subarray(2);
    if (data.length % 2) __fail("Un texto UTF-16 tiene una cantidad par de bytes");
    const view = new DataView(data.buffer, data.byteOffset, data.length);
    let out = "";
    for (let i = 0; i < data.length; i += 2) out += String.fromCharCode(view.getUint16(i, !big));
    return /[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/.test(out)
      ? __fail("Estos bytes no son texto UTF-16") : out;
  }
  return Array.from(data, (b) => kind === "windows-1252" && b >= 0x80 && b < 0xa0 ? __CP1252[b - 0x80] : String.fromCharCode(b)).join("");
}
function __guessEncoding(data) {
  if (data[0] === 0xef && data[1] === 0xbb && data[2] === 0xbf) return "utf-8";
  if (data[0] === 0xff && data[1] === 0xfe) return "utf-16le";
  if (data[0] === 0xfe && data[1] === 0xff) return "utf-16be";
  const sample = data.subarray(0, Math.min(data.length, 4096) & ~1);
  if (sample.length >= 4) {
    const [half, zeros] = [sample.length / 2, [0, 0]];
    sample.forEach((b, i) => { if (!b) zeros[i % 2]++; });
    if (zeros[1] * 10 >= half * 7 && zeros[0] * 10 < half) return "utf-16le";
    if (zeros[0] * 10 >= half * 7 && zeros[1] * 10 < half) return "utf-16be";
  }
  try { new TextDecoder("utf-8", { fatal: true }).decode(data, { stream: true }); return "utf-8"; } catch { return "windows-1252"; }
}

const __BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const __BASE32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
function __toBase(data, alphabet, bits, group) {
  const out = [];
  let buffer = 0, have = 0;
  for (const b of data) {
    buffer = buffer << 8 | b;
    have += 8;
    while (have >= bits) { have -= bits; out.push(alphabet[buffer >> have & (alphabet.length - 1)]); }
    buffer &= (1 << have) - 1;
  }
  if (have > 0) out.push(alphabet[buffer << (bits - have) & (alphabet.length - 1)]);
  while (group && out.length % group) out.push("=");
  return out.join("");
}
function __fromBase(text, bits, name, valueOf) {
  const out = [];
  let buffer = 0, have = 0, ended = false;
  for (const c of text.replace(/\s/g, "")) {
    if (c === "=") { ended = true; continue; }
    const v = ended ? -1 : valueOf(c);
    if (v < 0) __fail(`'${c}' no puede ir ahí en un texto ${name}`);
    buffer = buffer << bits | v;
    have += bits;
    if (have >= 8) { have -= 8; out.push(buffer >> have); }
    buffer &= (1 << have) - 1;
  }
  return have >= bits || buffer ? __fail(`El texto ${name} está incompleto`) : __newBytes(out);
}
let __crcTable;
function __crc32(data, previous = 0n) {
  __crcTable ??= Uint32Array.from({ length: 256 }, (_, n) => {
    for (let i = 0; i < 8; i++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
    return n;
  });
  let crc = ~Number(previous);
  for (const b of data) crc = __crcTable[(crc ^ b) & 255] ^ (crc >>> 8);
  return BigInt(~crc >>> 0);
}
function __adler32(data, previous = 1n) {
  let [a, b] = [Number(previous) & 0xffff, Number(previous) >>> 16];
  for (const x of data) { a = (a + x) % 65521; b = (b + a) % 65521; }
  return BigInt(b) << 16n | BigInt(a);
}

const __sized = (n) => n >= 1n && n <= 8n ? Number(n) : __fail(`Un entero ocupa entre 1 y 8 bytes, no ${n}`);
const __floatSize = (n) => n === 4n || n === 8n ? Number(n) : __fail("Un decimal ocupa 4 u 8 bytes");
function __spot(at, size, total) {
  if (at < 0n || at + BigInt(size) > BigInt(total)) {
    __fail(`No hay ${size} byte(s) en la posición ${at}: son ${total} en total`);
  }
  return Number(at);
}
function __intBytes(v, n, big) {
  const size = __sized(n);
  const bits = BigInt(size) * 8n;
  if (size < 8 && (v >= 1n << bits || v < -(1n << (bits - 1n)))) __fail(`${v} no cabe en ${size} byte(s)`);
  const out = [];
  for (let i = 0; i < size; i++) out.push(Number(BigInt.asUintN(8, v >> BigInt(i * 8))));
  return big === true ? out.reverse() : out;
}
function __floatBytes(v, n, big) {
  const view = new DataView(new ArrayBuffer(__floatSize(n)));
  if (n === 4n) view.setFloat32(0, v, big !== true); else view.setFloat64(0, v, big !== true);
  return new Uint8Array(view.buffer);
}
const __bytesModule = {
  nuevo: (n = 0n, v = 0n) => n >= 0n && n <= 1073741824n ? new __Bytes(new Uint8Array(Number(n)).fill(__byte(v)))
    : __fail(`bytes.nuevo() crea entre 0 y 1073741824 bytes, no ${n}`),
  de_lista: (v) => new __Bytes(__seen(v, "bytes.de_lista").slice()),
  a_lista: (v) => Array.from(__seen(v, "bytes.a_lista"), BigInt),
  de_texto: (s, kind) => new __Bytes(__encode(__want(s, "text", "bytes.de_texto"), kind)),
  a_texto: (v, kind) => __decode(__seen(v, "bytes.a_texto"), kind),
  codificacion: (v) => __guessEncoding(__seen(v, "bytes.codificacion")),
  unir: (parts) => __joinBytes(__want(parts, "list", "bytes.unir").map((p) => __loose(p, "bytes.unir"))),
  agregar: (target, v) => { __want(target, "bytes", "bytes.agregar").append(__loose(v, "bytes.agregar").slice()); },
  agregar_entero: (target, v, n, big) => { __want(target, "bytes", "bytes.agregar_entero").append(__intBytes(v, n, big)); },
  agregar_decimal: (target, v, n, big) => {
    __want(target, "bytes", "bytes.agregar_decimal").append(__floatBytes(__num(v, "bytes.agregar_decimal"), n, big));
  },
  entero: (v, at, n, big, signed) => {
    const data = __seen(v, "bytes.entero");
    const size = __sized(n);
    const from = __spot(at, size, data.length);
    const raw = Array.from(data.subarray(from, from + size));
    if (big !== true) raw.reverse();
    const whole = raw.reduce((sum, b) => sum << 8n | BigInt(b), 0n);
    return signed === true || size === 8 ? BigInt.asIntN(size * 8, whole) : whole;
  },
  decimal: (v, at, n, big) => {
    const data = __seen(v, "bytes.decimal");
    const from = __spot(at, __floatSize(n), data.length);
    const view = new DataView(data.buffer, data.byteOffset + from, Number(n));
    return n === 4n ? view.getFloat32(0, big !== true) : view.getFloat64(0, big !== true);
  },
  poner: (target, at, v) => {
    const block = __loose(v, "bytes.poner").slice();
    __want(target, "bytes", "bytes.poner").data.set(block, __spot(at, block.length, target.size));
  },
  poner_entero: (target, at, v, n, big) => {
    const raw = __intBytes(v, n, big);
    __want(target, "bytes", "bytes.poner_entero").data.set(raw, __spot(at, raw.length, target.size));
  },
  buscar: (v, what, from = 0n) => {
    const [data, wanted] = [__seen(v, "bytes.buscar"), __loose(what, "bytes.buscar")];
    return BigInt(__findIn(data, wanted, Math.max(0, Number(from))));
  },
  hex: (v) => __hex(__loose(v, "bytes.hex")),
  de_hex: (s) => {
    const digits = __want(s, "text", "bytes.de_hex").replace(/\s/g, "");
    const bad = /[^0-9a-f]/iu.exec(digits);
    if (bad) __fail(`'${bad[0]}' no es una cifra hexadecimal`);
    if (digits.length % 2) __fail("Cada byte son dos cifras hexadecimales: falta una");
    return __newBytes((digits.match(/../g) ?? []).map((p) => parseInt(p, 16)));
  },
  base64: (v, url) => {
    const s = __toBase(__loose(v, "bytes.base64"), __BASE64, 6, url === true ? 0 : 4);
    return url === true ? s.replaceAll("+", "-").replaceAll("/", "_") : s;
  },
  de_base64: (s) => __fromBase(__want(s, "text", "bytes.de_base64"), 6, "Base64",
    (c) => __BASE64.indexOf(c === "-" ? "+" : c === "_" ? "/" : c)),
  base32: (v) => __toBase(__loose(v, "bytes.base32"), __BASE32, 5, 8),
  de_base32: (s) => __fromBase(__want(s, "text", "bytes.de_base32"), 5, "Base32", (c) => __BASE32.indexOf(c.toUpperCase())),
  crc32: (v, previous) => __crc32(__loose(v, "bytes.crc32"), previous),
  adler32: (v, previous) => __adler32(__loose(v, "bytes.adler32"), previous),
  sha256: (v) => __sha256(__loose(v, "bytes.sha256")),
};

// ---------- XML ----------
const __XML_NAMES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
// Mirrors xml.rs: tags and texts from a position, and the position that follows.
function __cutXml(text, from, count) {
  let at = from;
  const bad = (what) => __fail(`XML inválido en la línea ${text.slice(0, at).split("\n").length}: ${what}`);
  const decode = (raw) => raw.replace(/\r\n?/g, "\n").replace(/&([^;]{0,11};)?/g, (_, name) => {
    if (name === undefined) return bad("un '&' suelto se escribe &amp;");
    name = name.slice(0, -1);
    if (Object.hasOwn(__XML_NAMES, name)) return __XML_NAMES[name];
    const m = /^#(?:x([0-9a-fA-F]+)|(\d+))$/.exec(name);
    const n = m ? parseInt(m[1] ?? m[2], m[1] ? 16 : 10) : 0;
    const valid = (n >= 32 || n === 9 || n === 10 || n === 13) && n <= 0x10ffff && !(n >= 0xd800 && n < 0xe000);
    return valid ? String.fromCodePoint(n) : bad(`no se conoce '&${name};'`);
  });
  const until = (mark, size, what) => {
    const end = text.indexOf(mark, at + size);
    return end >= 0 ? end : bad(what);
  };
  const read = (pattern) => {
    pattern.lastIndex = at;
    const m = pattern.exec(text);
    if (m) at = pattern.lastIndex;
    return m;
  };
  const NAME = /[A-Za-z_:\u0080-\uffff][-.\w:\u0080-\uffff]*/y;
  const SPACES = /[ \t\r\n]+/y;
  const name = () => read(NAME)?.[0] ?? bad("se esperaba un nombre. Un '<' suelto se escribe &lt;");
  const out = [];
  let words = null;
  if (at === 0 && text[0] === "\ufeff") at = 1;
  while (at < text.length) {
    let open = text.indexOf("<", at);
    if (open < 0) open = text.length;
    if (open > at) { words = (words ?? "") + decode(text.slice(at, open)); at = open; }
    if (at >= text.length) break;
    if (text.startsWith("<![CDATA[", at)) {
      const end = until("]]>", 9, "un CDATA sin terminar");
      words = (words ?? "") + text.slice(at + 9, end);
      at = end + 3;
      continue;
    }
    if (text.startsWith("<!--", at)) { at = until("-->", 4, "un comentario sin terminar") + 3; continue; }
    if (text.startsWith("<?", at)) { at = until("?>", 0, "una instrucción sin terminar") + 2; continue; }
    if (text.startsWith("<!", at)) {
      let depth = 0, quote = "", end = -1;
      for (let i = at; i < text.length && end < 0; i++) {
        const c = text[i];
        if (quote) { if (c === quote) quote = ""; } else if (c === '"' || c === "'") quote = c;
        else if (c === "<" || c === "[") depth++;
        else if (c === "]") depth--;
        else if (c === ">" && --depth <= 0) end = i;
      }
      if (end < 0) bad("un DOCTYPE sin terminar");
      at = end + 1;
      continue;
    }
    if (words !== null) { out.push(words); words = null; }
    if (out.length >= count) break;
    at++;
    if (text[at] === "/") {
      at++;
      const closed = name();
      read(SPACES);
      if (text[at++] !== ">") { at--; bad("una etiqueta de cierre mal escrita"); }
      out.push([closed]);
      continue;
    }
    const tag = name();
    const attributes = new Map();
    for (;;) {
      const apart = read(SPACES);
      if (text[at] === ">") { at++; out.push([tag, attributes]); break; }
      if (text.startsWith("/>", at)) { at += 2; out.push([tag, attributes], [tag]); break; }
      if (at >= text.length) bad("una etiqueta sin terminar");
      if (!apart) bad("falta un espacio antes de un atributo");
      const key = name();
      read(SPACES);
      if (text[at] !== "=") bad(`el atributo '${key}' no tiene valor`);
      at++;
      read(SPACES);
      const quote = text[at];
      if (quote !== '"' && quote !== "'") bad(`el valor de '${key}' va entre comillas`);
      at++;
      const end = until(quote, 0, `falta cerrar las comillas de '${key}'`);
      const raw = text.slice(at, end);
      if (raw.includes("<")) bad("un '<' dentro de un atributo se escribe &lt;");
      const value = decode(raw);
      at = end + 1;
      if (attributes.has(key)) bad(`el atributo '${key}' está dos veces`);
      if (attributes.size >= 1000) bad("una etiqueta con demasiados atributos");
      attributes.set(key, value);
    }
  }
  if (words !== null) out.push(words);
  return [out, at >= text.length ? -1n : BigInt(at)];
}

const __natives = {
  say: (...args) => __write(args.map((v) => __text(v)).join(" ") + "\n"),
  print: (...args) => __write(args.map((v) => __text(v)).join(" ")),
  input: (msg = "") => { __flush(); return __host.input(__text(msg)); },
  len: (v) => {
    if (typeof v === "string") return BigInt(__letters(v).length);
    if (Array.isArray(v)) return BigInt(v.length);
    if (v instanceof __Bytes) return BigInt(v.size);
    const fields = v instanceof __Shape ? v.fields : v;
    return fields instanceof Map ? BigInt(fields.size) : __fail(`len() no soporta '${__type(v)}'`);
  },
  text: (v) => __text(v),
  format: __format,
  range: __rangeList,
  reduce: (list, first, f) => [...__want(list, "list", "reducir")].reduce((acc, v) => __call(f, [acc, v]), first),
  char_code: (s) => __want(s, "text", "codigo") === "" ? __fail("codigo() necesita un texto con al menos una letra")
    : BigInt(s.codePointAt(0)),
  from_code: (n) => {
    const code = Number(__want(n, "int", "caracter"));
    const valid = code >= 0 && code <= 0x10ffff && !(code >= 0xd800 && code < 0xe000);
    return valid ? String.fromCodePoint(code) : __fail(`${n} no es el código de una letra`);
  },
  int: (v) => {
    if (typeof v === "bigint") return v;
    if (typeof v === "boolean") return v ? 1n : 0n;
    if (typeof v === "number") return __toInt(v);
    const s = __want(v, "text", "int").trim();
    const n = /^[+-]?\d+$/.test(s) ? BigInt(s.replace(/^\+/, "")) : null;
    return n !== null && __fitsInt(n) ? n : __fail(`No se puede convertir '${v}' a int`);
  },
  float: (v) => {
    if (__isNum(v)) return Number(v);
    const s = __want(v, "text", "float").trim();
    if (/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(s)) return Number(s);
    if (/^[+-]?(inf|infinity)$/i.test(s)) return s[0] === "-" ? -Infinity : Infinity;
    return /^[+-]?nan$/i.test(s) ? NaN : __fail(`No se puede convertir '${v}' a float`);
  },
  type_of: (v) => __type(v),
  push: (list, v) => {
    if (list instanceof __Bytes) return void list.append([__byte(v)]);
    __want(list, "list", "push").push(v);
  },
  pop: (list) => {
    if (list instanceof __Bytes) return list.size ? BigInt(list.room[--list.size]) : __fail("No se puede hacer pop() sin bytes");
    return __want(list, "list", "pop").length ? list.pop() : __fail("No se puede hacer pop() en una lista vacía");
  },
  map: (list, f) => [...__want(list, "list", "map")].map((x) => __call(f, [x])),
  filter: (list, f) => [...__want(list, "list", "filter")].filter((x) => {
    const keep = __call(f, [x]);
    return typeof keep === "boolean" ? keep : __fail(`La acción de filter() debe dar 'bool', no '${__type(keep)}'`);
  }),
  sum: (list) => __want(list, "list", "sum").reduce((a, b, i) => {
    if (b instanceof __Shape) return i === 0 ? b : __add(a, b);
    return __isNum(b) ? __add(a, b) : __fail(`sum() no puede sumar '${__type(b)}'`);
  }, 0n),
  upper: (s) => __want(s, "text", "upper").toUpperCase(),
  lower: (s) => __want(s, "text", "lower").toLowerCase(),
  reverse: (v) => {
    if (typeof v === "string") return [...v].reverse().join("");
    if (v instanceof __Bytes) return new __Bytes(v.data.slice().reverse());
    return [...__want(v, "list", "reverse")].reverse();
  },
  trim: (s) => __want(s, "text", "trim").trim(),
  split: (s, sep) => {
    const parts = __want(s, "text", "split").split(__want(sep, "text", "split"));
    return sep === "" ? [...s] : parts;
  },
  join: (list, sep) => __want(list, "list", "join").map((v) => __text(v)).join(__want(sep, "text", "join")),
  replace: (s, from, to) => {
    __want(to, "text", "replace");
    return __want(s, "text", "replace").replaceAll(__want(from, "text", "replace"), () => to);
  },
  contains: (v, x) => {
    if (v instanceof __Bytes) return __findBytes(v, x) >= 0;
    if (Array.isArray(v)) return v.some((y) => __same(y, x));
    if (v instanceof Map) return v.has(__key(x));
    return __want(v, "text", "contains").includes(__want(x, "text", "contains"));
  },
  sort: (list) => __sorted(__want(list, "list", "ordenar").map((v) => [v, v])),
  sort_by: (list, f) => __sorted(__want(list, "list", "ordenar_por").map((v) => [__call(f, [v]), v])),
  keys: (v) => [...__fields(v).keys()],
  values: (v) => [...__fields(v).values()],
  remove: (v, key) => {
    if (v instanceof __Bytes) {
      const at = __position(key, v.size);
      const value = BigInt(v.room[at]);
      v.room.copyWithin(at, at + 1, v.size--);
      return value;
    }
    if (Array.isArray(v)) return v.splice(__position(key, v.length), 1)[0];
    if (!(v instanceof Map)) __fail(`quitar() espera (mapa, clave) o (lista, índice), no ('${__type(v)}', '${__type(key)}')`);
    const value = __index(v, key);
    v.delete(key);
    return value;
  },
  slice: __cut,
  index_of: (v, x) => {
    if (v instanceof __Bytes) return BigInt(__findBytes(v, x));
    if (Array.isArray(v)) return BigInt(v.findIndex((y) => __same(y, x)));
    if (typeof v !== "string" || typeof x !== "string") __fail(`posicion() busca en una lista o un texto dentro de otro, no '${__type(x)}' en '${__type(v)}'`);
    const at = v.indexOf(x);
    return at < 0 ? -1n : BigInt(__letters(v.slice(0, at)).length);
  },
  fail: (msg) => __fail(__text(msg)),
  attempt: (f) => {
    try { return new Map([["ok", true], ["valor", __call(f, [])], ["error", ""]]); } catch (e) {
      return new Map([["ok", false], ["valor", __void], ["error", __message(e)]]);
    }
  },
  wait: __wait,
  starts_with: (s, p) => __want(s, "text", "starts_with").startsWith(__want(p, "text", "starts_with")),
  ends_with: (s, p) => __want(s, "text", "ends_with").endsWith(__want(p, "text", "ends_with")),
};

const __modules = {
  math: {
    pi: Math.PI,
    e: Math.E,
    sqrt: (x) => Math.sqrt(__num(x, "math.sqrt")),
    pow: (a, b) => __num(a, "math.pow") ** __num(b, "math.pow"),
    abs: (x) => typeof x !== "bigint" ? Math.abs(__num(x, "math.abs"))
      : __fitsInt(-x) ? (x < 0n ? -x : x) : __fail("math.abs(): el resultado no cabe en un 'int'"),
    floor: __round("math.floor", Math.floor),
    ceil: __round("math.ceil", Math.ceil),
    trunc: __round("math.trunc", Math.trunc),
    round: (x, decimals) => {
      const n = __num(x, "math.round");
      // Adding 0.5 first would change numbers with no room for that digit.
      const half = (v) => Math.abs(v - Math.trunc(v)) >= 0.5 ? Math.trunc(v) + Math.sign(v) : Math.trunc(v);
      if (decimals === undefined) return typeof x === "bigint" ? x : __toInt(half(n));
      if (typeof x === "bigint") return n;
      const scale = 10 ** Math.min(15, Math.max(0, Number(decimals)));
      const scaled = half(n * scale) / scale;
      return Number.isFinite(scaled) ? scaled : n;
    },
    tan: (x) => Math.tan(__num(x, "math.tan")),
    exp: (x) => Math.exp(__num(x, "math.exp")),
    log: (x, base) => Math.log(__num(x, "math.log")) / (base === undefined ? 1 : Math.log(__num(base, "math.log"))),
    log10: (x) => Math.log10(__num(x, "math.log10")),
    random: () => Math.random(),
    random_int: (min, max) => {
      const [a, b] = [__want(min, "int", "math.random_int"), __want(max, "int", "math.random_int")];
      if (a > b) __fail("math.random_int(min, max): min es mayor que max");
      return a + BigInt(Math.floor(Math.random() * Number(b - a + 1n)));
    },
    sin: (x) => Math.sin(__num(x, "math.sin")),
    cos: (x) => Math.cos(__num(x, "math.cos")),
    min: (a, b) => typeof a === "bigint" && typeof b === "bigint" ? (a < b ? a : b)
      : Math.min(__num(a, "math.min"), __num(b, "math.min")),
    max: (a, b) => typeof a === "bigint" && typeof b === "bigint" ? (a > b ? a : b)
      : Math.max(__num(a, "math.max"), __num(b, "math.max")),
  },
  bits: {
    y: (a, b) => __want(a, "int", "bits.y") & __want(b, "int", "bits.y"),
    o: (a, b) => __want(a, "int", "bits.o") | __want(b, "int", "bits.o"),
    xor: (a, b) => __want(a, "int", "bits.xor") ^ __want(b, "int", "bits.xor"),
    no: (a) => ~__want(a, "int", "bits.no"),
    izquierda: (a, n) => n >= 0n && n < 64n ? BigInt.asIntN(64, a << n) : __fail(`Se mueven entre 0 y 63 bits, no ${n}`),
    derecha: (a, n) => n >= 0n && n < 64n ? a >> n : __fail(`Se mueven entre 0 y 63 bits, no ${n}`),
  },
  json: { stringify: (v) => __jsonText(v), parse: (s) => __jsonParse(__want(s, "text", "json.parse")) },
  path: {
    join: (a, b) => b.startsWith("/") ? b : a === "" || a.endsWith("/") ? a + b : `${a}/${b}`,
    name: (p) => p.replace(/\/+$/, "").split("/").pop(),
    ext: (p) => /[^/]\.([^./]*)$/.exec(p)?.[1] ?? "",
    parent: (p) => /^(.*)\/[^/]+\/*$/.exec(p)?.[1] ?? "",
  },
  time: {
    now: () => BigInt(Date.now()),
    today: () => __dateText(Date.now(), "YYYY-MM-DD", true),
    iso: () => __dateText(Date.now(), "YYYY-MM-DDTHH:mm:ss", true) + "Z",
    clock: () => __dateText(Date.now(), "HH:mm:ss", true),
    format: (ms, pattern, utc) => __dateText(__want(ms, "int", "time.format"), pattern, utc === true),
    parse: (s) => __dateRead(__want(s, "text", "time.parse")),
    parts: (ms, utc) => {
      const p = __dateParts(__want(ms, "int", "time.parts"), utc === true);
      return new Map(Object.entries({
        anio: p.y, mes: p.mo, dia: p.d, hora: p.h, minuto: p.mi, segundo: p.s, dia_semana: p.wd,
      }).map(([k, v]) => [k, BigInt(v)]));
    },
    make: (m, utc) => {
      const start = { anio: 1970n, mes: 1n, dia: 1n, hora: 0n, minuto: 0n, segundo: 0n };
      return BigInt(__dateMs(Object.entries(start).map(([k, v]) => Number(m.get(k) ?? v)), utc === true));
    },
  },
  crypto: {
    sha256: (s) => __sha256(__utf8(__want(s, "text", "crypto.sha256"))),
    b64_encode: (s) => btoa(Array.from(__utf8(s), (b) => String.fromCharCode(b)).join("")),
    b64_decode: (s) => {
      try {
        const bytes = Uint8Array.from(atob(s), (c) => c.charCodeAt(0));
        return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
      } catch { return __fail("Base64 inválido"); }
    },
    random_hex: (n) => __hex(__random(Number(n))),
    uuid: () => {
      const b = __random(16);
      b[6] = (b[6] & 0x0f) | 0x40;
      b[8] = (b[8] & 0x3f) | 0x80;
      return __hex(b).replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, "$1-$2-$3-$4-$5");
    },
  },
  regex: {
    is_match: (p, s) => __regex(p).test(s),
    find_all: (p, s) => [...s.matchAll(__regex(p))].map((m) => m[1] ?? m[0]),
    replace: (p, to, s) => s.replace(__regex(p), () => to),
    search: (p, s, from = 0n) => {
      const pattern = __regex(p);
      pattern.lastIndex = [...s].slice(0, Number(from < 0n ? 0n : from)).join("").length;
      const m = from > BigInt(s.length) ? null : pattern.exec(s);
      return m ? __regexMatch(m) : __void;
    },
    matches: (p, s) => [...s.matchAll(__regex(p))].map(__regexMatch),
    split: (p, s) => {
      const out = [];
      let last = 0;
      for (const m of s.matchAll(__regex(p))) {
        if (m[0] === "") continue;
        out.push(s.slice(last, m.index));
        last = m.index + m[0].length;
      }
      return [...out, s.slice(last)];
    },
  },
  // Here only one thing happens at a time, so it is always the turn of whoever asks.
  canal: { turno: (name, f) => { __want(name, "text", "canal.turno"); return __call(f, []); } },
  bytes: __bytesModule,
  xml: {
    trocear: (s, from = 0n, count = 9007199254740991n) =>
      __cutXml(__want(s, "text", "xml.trocear"), Math.max(0, Number(from)), Math.max(1, Number(count))),
  },
  csv: { parse: (s, separator) => __csv(__want(s, "text", "csv.parse"), separator) },
  web: {
    // The `Html` of std/html, or any other shape that knows how to be a text.
    html: (s) => __response(200n, "text/html", __own(s, "text", []) ?? s),
    text: (s) => __response(200n, "text/plain", s),
    json: (v) => __response(200n, "application/json", __jsonText(v)),
    status: (code, s = "") => __response(code, "text/plain", __text(s)),
    sse: (items) => __response(200n, "text/event-stream",
      items.map((v) => `data: ${__text(v).replace(/\r\n?|\n/g, "\ndata: ")}\n\n`).join("")),
    escape: (v) => __escapeHtml(__text(v)),
    form: (s) => new Map(new URLSearchParams(s)),
  },
};
const __aliases = {
  ordenar: "sort", ordenar_por: "sort_by", claves: "keys", valores: "values", quitar: "remove", cortar: "slice",
  posicion: "index_of", fallar: "fail", intentar: "attempt", esperar: "wait", rango: "range", formatear: "format",
  __rango: "range", __formatear: "format", reducir: "reduce", codigo: "char_code", caracter: "from_code",
};

for (const [name, fn] of Object.entries(__natives)) __def($0, name, new __Builtin(name, fn), false);
for (const [name, original] of Object.entries(__aliases)) __def($0, name, __get($0, original), false);
for (const [name, members] of Object.entries(__host.modules)) __modules[name] = { ...__modules[name], ...members };
for (const [name, members] of Object.entries(__modules)) {
  const module = new Map();
  for (const [key, v] of Object.entries(members)) {
    module.set(key, typeof v === "function" ? new __Builtin(`${name}.${key}`, v) : v);
  }
  // Marks the map as native, so asking for something the host lacks explains it.
  module.native = name;
  __def($0, name, module, false);
}
for (const name of ["fs", "sqlite", "canal", "http", "umbrix", "lienzo", "tensor", "imagen"]) {
  if (!__modules[name]) __def($0, name, new __Missing(name), false);
}
const __nativeNames = [...$0.vars.keys()];
