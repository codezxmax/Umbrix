// Umbrix runtime for the browser. Every rule here mirrors the interpreter in
// crates/umbrix-eval: int = BigInt, float = Number, text = string, list = Array,
// map = Map, void = null.
const __void = null;
const __MAX_DEPTH = 500;

class __Error extends Error {}
class __Shape { constructor(name, fields) { this.name = name; this.fields = fields; } }
class __Act { constructor(name, params, env, fn, defaults) { Object.assign(this, { name, params, env, fn, defaults }); } }
class __Variant { constructor(set, name) { this.set = set; this.name = name; } }
class __Task { constructor(run, reported) { this.run = run; this.reported = reported; } }
class __Builtin { constructor(name, fn) { this.name = name; this.fn = fn; } }
// Native module without browser equivalent: its functions exist but fail when called.
class __Missing { constructor(name) { this.name = name; } }

const __fail = (msg) => { throw new __Error(msg); };
const __isNum = (v) => typeof v === "bigint" || typeof v === "number";
const __int = (v) => BigInt.asIntN(64, v);
const __float = (v) => Number(v);
const __utf8 = (s) => new TextEncoder().encode(s);
const __hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

// ---------- Scopes: each variable is stored as [value, mutable] ----------
const __scope = (parent) => ({ vars: new Map(), parent });
const $0 = __scope(null);

function __find(env, name) {
  for (let e = env; e; e = e.parent) {
    const slot = e.vars.get(name);
    if (slot) return slot;
  }
  return __fail(`Variable no definida '${name}'`);
}
const __get = (env, name) => __find(env, name)[0];
function __def(env, name, value, mutable) { env.vars.set(name, [value, mutable]); }
function __assign(env, name, value) {
  const slot = __find(env, name);
  if (!slot[1]) __fail(`No se puede modificar '${name}' (definida con 'def')`);
  slot[0] = value;
}
function __defFields(env, names, value, mutable) {
  const fields = value instanceof __Shape ? value.fields : value;
  if (!(fields instanceof Map)) __fail(`No se puede desestructurar como mapa un valor de tipo '${__type(value)}'`);
  for (const n of names) __def(env, n, fields.has(n) ? fields.get(n) : __void, mutable);
}
function __defItems(env, names, value, mutable) {
  if (!Array.isArray(value)) __fail(`No se puede desestructurar como lista un valor de tipo '${__type(value)}'`);
  names.forEach((n, i) => __def(env, n, i < value.length ? value[i] : __void, mutable));
}

// ---------- Values ----------
function __type(v) {
  if (v === null) return "void";
  if (typeof v === "bigint") return "int";
  if (typeof v === "number") return "float";
  if (typeof v === "boolean") return "bool";
  if (typeof v === "string") return "text";
  if (Array.isArray(v)) return "list";
  if (v instanceof __Shape) return v.name;
  if (v instanceof __Variant) return v.set;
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
  if (v === null || v === undefined) return "void";
  if (typeof v === "string") return v;
  if (typeof v === "number") return __floatText(v);
  if (typeof v !== "object") return String(v);
  if (v instanceof __Act) return `<act ${v.name}>`;
  if (v instanceof __Builtin) return `<builtin ${v.name}>`;
  if (v instanceof __Missing) return `<${v.name}>`;
  if (v instanceof __Variant) return v.name;
  if (v instanceof __Task) return "<tarea>";
  if (parents.includes(v) || parents.length >= __MAX_DEPTH) return "...";
  const inside = [...parents, v];
  if (Array.isArray(v)) return `[${v.map((x) => __text(x, inside)).join(", ")}]`;
  const fields = v instanceof __Shape ? v.fields : v;
  const pairs = [...fields].map(([k, x]) => `${k}: ${__text(x, inside)}`).sort();
  return `${v instanceof __Shape ? v.name + " " : ""}{ ${pairs.join(", ")} }`;
}

function __eq(a, b, depth = 0) {
  if (depth > __MAX_DEPTH) return false;
  if (__isNum(a) && __isNum(b)) return typeof a === typeof b ? a === b : Number(a) === Number(b);
  if (a instanceof __Act || a instanceof __Builtin || a instanceof __Task) return false;
  if (a instanceof __Variant) return b instanceof __Variant && a.set === b.set && a.name === b.name;
  if (a === b) return true;
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((x, i) => __eq(x, b[i], depth + 1));
  }
  if (a instanceof __Shape && b instanceof __Shape) {
    return a.name === b.name && __eq(a.fields, b.fields, depth);
  }
  if (a instanceof Map && b instanceof Map) {
    return a.size === b.size && [...a].every(([k, x]) => b.has(k) && __eq(x, b.get(k), depth + 1));
  }
  return false;
}

function __cmp(a, b) {
  const comparable = (__isNum(a) && __isNum(b)) || (typeof a === "string" && typeof b === "string");
  if (!comparable) __fail(`No se pueden comparar '${__type(a)}' y '${__type(b)}'`);
  if (typeof a !== typeof b) { a = Number(a); b = Number(b); }
  return a < b ? -1 : a > b ? 1 : 0;
}

function __add(a, b) {
  if (typeof a === "string" && typeof b === "string") return a + b;
  if (!__isNum(a) || !__isNum(b)) __fail(`No se puede sumar '${__type(a)}' y '${__type(b)}'`);
  return typeof a === "bigint" && typeof b === "bigint" ? __int(a + b) : Number(a) + Number(b);
}

function __arith(op, a, b) {
  if (!__isNum(a) || !__isNum(b) || (op === "%" && typeof a !== typeof b)) {
    __fail(`Operador '${op}' inválido entre '${__type(a)}' y '${__type(b)}'`);
  }
  const ints = typeof a === "bigint" && typeof b === "bigint";
  if (op === "/" && Number(b) === 0) __fail("División por cero");
  if (op === "%" && ints && b === 0n) __fail("Módulo por cero");
  if (!ints) { a = Number(a); b = Number(b); }
  const r = op === "-" ? a - b : op === "*" ? a * b : op === "/" ? a / b : a % b;
  return ints ? __int(r) : r;
}

const __neg = (v) => __isNum(v) ? (typeof v === "bigint" ? __int(-v) : -v)
  : __fail(`Operador unario inválido para '${__type(v)}'`);
const __not = (v) => typeof v === "boolean" ? !v : __fail(`Operador unario inválido para '${__type(v)}'`);
const __bool = (v, op) => typeof v === "boolean" ? v : __fail(`El operador '${op}' requiere booleanos`);
const __cond = (v, what) => typeof v === "boolean" ? v
  : __fail(`La condición de '${what}' debe ser 'bool', se obtuvo '${__type(v)}'`);
const __times = (v) => typeof v === "bigint" ? v : __fail(`'loop N' requiere un 'int', no '${__type(v)}'`);

function* __range(a, b) {
  if (typeof a !== "bigint" || typeof b !== "bigint") {
    __fail(`El rango '..' requiere enteros, se obtuvo '${__type(a)}' y '${__type(b)}'`);
  }
  for (let i = a; i < b; i++) yield i;
}
function __iter(v) {
  if (Array.isArray(v) || typeof v === "string") return [...v];
  return v instanceof Map ? [...v.keys()] : __fail(`No se puede iterar sobre '${__type(v)}'`);
}
function __pairs(v) {
  if (Array.isArray(v)) return v.map((x, i) => [BigInt(i), x]);
  const fields = v instanceof __Shape ? v.fields : v;
  return fields instanceof Map ? [...fields]
    : __fail(`'loop clave, valor in' recorre mapas y listas, no '${__type(v)}'`);
}
const __noCase = (v) => __fail(`Ningún caso de 'match' coincide con '${__text(v)}'`);

// ---------- Fields and indexes ----------
const __shapes = new Map();
function __shape(name, fields, methods) {
  __shapes.set(name, { fields, methods: new Map(Object.entries(methods)) });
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
    return new __Builtin(`${obj.name}.${name}`, () => __fail(`${obj.name}.${name}() no está disponible en el navegador`));
  }
  if (obj instanceof Map) {
    if (obj.has(name)) return obj.get(name);
    return __fail(obj.native ? `${obj.native}.${name}() no está disponible en el navegador`
      : `El mapa no contiene la clave '${name}'`);
  }
  if (!(obj instanceof __Shape)) return __fail(`No se puede leer el campo '${name}' en '${__type(obj)}'`);
  if (obj.fields.has(name)) return obj.fields.get(name);
  const method = __shapes.get(obj.name)?.methods.get(name);
  if (!method) return __fail(`El shape '${obj.name}' no tiene el campo ni método '${name}'`);
  const scope = __scope($0);
  __def(scope, "self", obj, true);
  return method(scope);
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
  if (typeof obj === "string") obj = [...obj];
  if (!Array.isArray(obj)) __fail(`No se puede indexar '${__type(obj)}'`);
  return obj[__position(index, obj.length)];
}

function __setIndex(value, obj, index) {
  if (obj instanceof Map) obj.set(__key(index), value);
  else if (Array.isArray(obj)) obj[__position(index, obj.length)] = value;
  else __fail(`No se puede asignar por índice a '${__type(obj)}'`);
}

// ---------- Calls ----------
const __act = (name, params, env, fn, defaults = []) => new __Act(name, params, env, fn, defaults);

function __call(f, args) {
  if (f instanceof __Builtin) {
    const r = f.fn(...args);
    return r === undefined ? __void : r;
  }
  if (!(f instanceof __Act)) __fail(`No se puede invocar un valor de tipo '${__type(f)}'`);
  const total = f.params.length;
  const required = total - f.defaults.length;
  if (args.length < required || args.length > total) {
    const expected = required === total ? total : `entre ${required} y ${total}`;
    __fail(`La acción '${f.name}' esperaba ${expected} argumento(s), pero recibió ${args.length}`);
  }
  const scope = __scope(f.env);
  f.params.forEach((p, i) => {
    __def(scope, p, i < args.length ? args[i] : f.defaults[i - required](scope), false);
  });
  const r = f.fn(scope);
  return r === undefined ? __void : r;
}

function __rescue(attempt, fallback) {
  let value;
  try { value = attempt(); } catch { return fallback(); }
  return value;
}

// ---------- spawn: runs when someone waits for it, or after the main program ----------
const __tasks = [];
const __shared = [__Builtin, __Missing, __Variant, __Task];
function __copy(v, seen) {
  if (v === null || typeof v !== "object" || __shared.some((c) => v instanceof c)) return v;
  if (seen.has(v)) return seen.get(v);
  const make = (copy, fill) => { seen.set(v, copy); fill(copy); return copy; };
  if (Array.isArray(v)) return make([], (c) => v.forEach((x) => c.push(__copy(x, seen))));
  if (v.native) return v;
  if (v instanceof Map) return make(new Map(), (c) => v.forEach((x, k) => c.set(k, __copy(x, seen))));
  if (v instanceof __Shape) return make(new __Shape(v.name, null), (c) => { c.fields = __copy(v.fields, seen); });
  if (v instanceof __Act) {
    return make(new __Act(v.name, v.params, null, v.fn, v.defaults), (c) => { c.env = __copy(v.env, seen); });
  }
  return make(__scope(null), (c) => {
    c.parent = __copy(v.parent, seen);
    v.vars.forEach(([x, mutable], k) => c.vars.set(k, [__copy(x, seen), mutable]));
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
  if (v instanceof __Variant) return JSON.stringify(v.name);
  if (v === null || v instanceof __Act || v instanceof __Task || v instanceof __Builtin || v instanceof __Missing) return "null";
  if (parents.includes(v)) __fail("No se puede convertir a JSON un valor que se contiene a sí mismo");
  if (parents.length >= __MAX_DEPTH) __fail("No se puede convertir a JSON: demasiados niveles anidados");
  const inside = [...parents, v];
  if (Array.isArray(v)) return `[${v.map((x) => __jsonText(x, inside)).join(",")}]`;
  const fields = v instanceof __Shape ? v.fields : v;
  return `{${[...fields.keys()].sort().map((k) => `${JSON.stringify(k)}:${__jsonText(fields.get(k), inside)}`).join(",")}}`;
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
      v = big !== null && big === __int(big) ? big : Number(current[3]);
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
const __out = document.getElementById("out");
let __pending = "";
function __flush() { __out.append(__pending); __pending = ""; }
function __write(s) { __pending += s; if (__pending.length > 65536) __flush(); }
const __say = (v) => __write(__text(v) + "\n");
function __showError(prefix, e) {
  __flush();
  const line = document.createElement("span");
  line.className = "error";
  const msg = e instanceof RangeError ? "Recursión demasiado profunda" : e.message;
  line.textContent = `${prefix}: ${msg}\n`;
  __out.append(line);
  if (!(e instanceof __Error)) console.error(e);
}
async function __run(main) {
  try { await main(); } catch (e) { __showError("Error de ejecución", e); }
  while (__tasks.length) {
    const task = __finish(__tasks.shift());
    if (task.error && !task.reported) __showError("[paralelo] Error de ejecución", task.error);
  }
  __flush();
}

// ---------- Native library ----------
const __want = (v, type, fn) => __type(v) === type ? v : __fail(`${fn}() requiere '${type}', no '${__type(v)}'`);
const __num = (v, fn) => __isNum(v) ? Number(v) : __fail(`${fn}() requiere un número`);
const __toInt = (v) => {
  if (Number.isNaN(v)) return 0n;
  if (v >= 2 ** 63) return 2n ** 63n - 1n;
  return v <= -(2 ** 63) ? -(2n ** 63n) : BigInt(Math.trunc(v));
};
const __escapeHtml = (s) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const __random = (n) => crypto.getRandomValues(new Uint8Array(n));
const __response = (status, type, body) => new Map([
  ["__web_response", true], ["status", status], ["content_type", `${type}; charset=utf-8`], ["body", body],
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
  if (typeof a === "string" && typeof b === "string") return __cmp(__collate(a), __collate(b)) || __cmp(a, b);
  if (__isNum(a) && __isNum(b)) return __cmp(a, b);
  return __fail(`No se pueden ordenar juntos '${__type(a)}' y '${__type(b)}'`);
}
const __sorted = (keyed) => keyed.sort((a, b) => __order(a[0], b[0])).map((pair) => pair[1]);
const __fields = (v) => v instanceof Map ? v : v instanceof __Shape ? v.fields
  : __fail(`Se esperaba un mapa, no '${__type(v)}'`);
function __cut(v, start, end) {
  if (typeof v !== "string" && !Array.isArray(v)) __fail(`cortar() necesita un texto o una lista, no '${__type(v)}'`);
  const items = typeof v === "string" ? [...v] : v;
  const at = (n) => Number(n < 0n ? (n + BigInt(items.length) < 0n ? 0n : n + BigInt(items.length)) : n);
  const from = at(__want(start, "int", "cortar"));
  const cut = items.slice(from, end === undefined ? items.length : Math.max(from, at(__want(end, "int", "cortar"))));
  return typeof v === "string" ? cut.join("") : cut;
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
function __regex(pattern, flags) {
  try { return new RegExp(pattern, flags); } catch (e) { return __fail(`Expresión regular inválida: ${e.message}`); }
}
function __request(method, url, body, headers) {
  const xhr = new XMLHttpRequest();
  // Synchronous on purpose: Umbrix code expects the answer as the call's result.
  xhr.open(method.toUpperCase(), url, false);
  const custom = headers instanceof Map ? [...headers] : [];
  if (body !== undefined && !custom.some(([k]) => k.toLowerCase() === "content-type")) {
    xhr.setRequestHeader("Content-Type", "application/json");
  }
  for (const [k, v] of custom) xhr.setRequestHeader(k, __text(v));
  const data = body === undefined || typeof body === "string" ? body : __jsonText(body);
  try { xhr.send(data); } catch (e) { __fail(`No se pudo conectar con '${url}': ${e.message}`); }
  return xhr;
}
function __exchange(method, url, options = new Map()) {
  const xhr = __request(method, url, options.get("body"), options.get("headers"));
  const lines = xhr.getAllResponseHeaders().trim().split("\r\n").filter(Boolean);
  return new Map([
    ["status", BigInt(xhr.status)],
    ["ok", xhr.status >= 200 && xhr.status < 300],
    ["headers", new Map(lines.map((l) => [l.slice(0, l.indexOf(":")).toLowerCase(), l.slice(l.indexOf(":") + 1).trim()]))],
    ["body", xhr.responseText],
  ]);
}

const __natives = {
  say: (...args) => __write(args.map((a) => __text(a)).join(" ") + "\n"),
  print: (...args) => __write(args.map((a) => __text(a)).join(" ")),
  input: (msg = "") => { __flush(); return prompt(__text(msg)) ?? ""; },
  len: (v) => {
    if (typeof v === "string") return BigInt([...v].length);
    if (Array.isArray(v)) return BigInt(v.length);
    return v instanceof Map ? BigInt(v.size) : __fail(`len() no soporta '${__type(v)}'`);
  },
  text: (v) => __text(v),
  int: (v) => {
    if (typeof v === "bigint") return v;
    if (typeof v === "boolean") return v ? 1n : 0n;
    if (typeof v === "number") return __toInt(v);
    const s = __want(v, "text", "int").trim();
    const n = /^[+-]?\d+$/.test(s) ? BigInt(s.replace(/^\+/, "")) : null;
    return n !== null && n === __int(n) ? n : __fail(`No se puede convertir '${v}' a int`);
  },
  float: (v) => {
    if (__isNum(v)) return Number(v);
    const s = __want(v, "text", "float").trim();
    if (/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(s)) return Number(s);
    if (/^[+-]?(inf|infinity)$/i.test(s)) return s[0] === "-" ? -Infinity : Infinity;
    return /^[+-]?nan$/i.test(s) ? NaN : __fail(`No se puede convertir '${v}' a float`);
  },
  type_of: (v) => __type(v),
  push: (list, v) => { __want(list, "list", "push").push(v); },
  pop: (list) => __want(list, "list", "pop").length ? list.pop() : __fail("No se puede hacer pop() en una lista vacía"),
  map: (list, f) => [...__want(list, "list", "map")].map((x) => __call(f, [x])),
  filter: (list, f) => [...__want(list, "list", "filter")].filter((x) => __call(f, [x]) === true),
  sum: (list) => __want(list, "list", "sum").reduce(
    (a, b) => __isNum(b) ? __add(a, b) : __fail(`sum() no puede sumar '${__type(b)}'`), 0n),
  upper: (s) => __want(s, "text", "upper").toUpperCase(),
  lower: (s) => __want(s, "text", "lower").toLowerCase(),
  reverse: (v) => {
    if (typeof v === "string") return [...v].reverse().join("");
    return [...__want(v, "list", "reverse")].reverse();
  },
  trim: (s) => __want(s, "text", "trim").trim(),
  split: (s, sep) => {
    const parts = __want(s, "text", "split").split(__want(sep, "text", "split"));
    return sep === "" ? ["", ...s, ""] : parts;
  },
  join: (list, sep) => __want(list, "list", "join").map((v) => __text(v)).join(__want(sep, "text", "join")),
  replace: (s, from, to) => {
    __want(to, "text", "replace");
    return __want(s, "text", "replace").replaceAll(__want(from, "text", "replace"), () => to);
  },
  contains: (v, x) => {
    if (Array.isArray(v)) return v.some((y) => __eq(y, x));
    if (v instanceof Map) return v.has(__key(x));
    return __want(v, "text", "contains").includes(__want(x, "text", "contains"));
  },
  sort: (list) => __sorted(__want(list, "list", "ordenar").map((v) => [v, v])),
  sort_by: (list, f) => __sorted(__want(list, "list", "ordenar_por").map((v) => [__call(f, [v]), v])),
  keys: (v) => [...__fields(v).keys()],
  values: (v) => [...__fields(v).values()],
  remove: (v, key) => {
    if (Array.isArray(v)) return v.splice(__position(key, v.length), 1)[0];
    if (!(v instanceof Map)) __fail(`quitar() espera (mapa, clave) o (lista, índice), no ('${__type(v)}', '${__type(key)}')`);
    const value = __index(v, key);
    v.delete(key);
    return value;
  },
  slice: __cut,
  index_of: (v, x) => {
    if (Array.isArray(v)) return BigInt(v.findIndex((y) => __eq(y, x)));
    if (typeof v !== "string" || typeof x !== "string") __fail(`posicion() busca en una lista o un texto dentro de otro, no '${__type(x)}' en '${__type(v)}'`);
    const at = v.indexOf(x);
    return at < 0 ? -1n : BigInt([...v.slice(0, at)].length);
  },
  fail: (msg) => __fail(__text(msg)),
  attempt: (f) => {
    try { return new Map([["ok", true], ["valor", __call(f, [])], ["error", ""]]); } catch (e) {
      const msg = e instanceof RangeError ? "Recursión demasiado profunda" : e.message;
      return new Map([["ok", false], ["valor", 0n], ["error", msg]]);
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
    abs: (x) => typeof x === "bigint" ? (x < 0n ? -x : x) : Math.abs(__num(x, "math.abs")),
    floor: (x) => __toInt(Math.floor(__num(x, "math.floor"))),
    ceil: (x) => __toInt(Math.ceil(__num(x, "math.ceil"))),
    trunc: (x) => __toInt(__num(x, "math.trunc")),
    round: (x, decimals) => {
      const n = __num(x, "math.round");
      const half = (v) => Math.sign(v) * Math.floor(Math.abs(v) + 0.5);
      if (decimals === undefined) return __toInt(half(n));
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
    min: (a, b) => Math.min(__num(a, "math.min"), __num(b, "math.min")),
    max: (a, b) => Math.max(__num(a, "math.max"), __num(b, "math.max")),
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
    sleep: () => __fail("time.sleep() no está disponible en el navegador"),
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
    is_match: (p, s) => __regex(p, "s").test(s),
    find_all: (p, s) => [...s.matchAll(__regex(p, "gs"))].map((m) => m[1] ?? m[0]),
    replace: (p, to, s) => s.replace(__regex(p, "gs"), () => to),
  },
  csv: { parse: (s, separator) => __csv(__want(s, "text", "csv.parse"), separator) },
  os: { args: () => [], name: () => "web" },
  http: {
    get: (url, headers) => __request("GET", url, undefined, headers).responseText,
    delete: (url, headers) => __request("DELETE", url, undefined, headers).responseText,
    post: (url, body, headers) => __request("POST", url, body, headers).responseText,
    put: (url, body, headers) => __request("PUT", url, body, headers).responseText,
    patch: (url, body, headers) => __request("PATCH", url, body, headers).responseText,
    request: __exchange,
  },
  web: {
    html: (s) => __response(200n, "text/html", s),
    text: (s) => __response(200n, "text/plain", s),
    json: (v) => __response(200n, "application/json", __jsonText(v)),
    status: (code, s = "") => __response(code, "text/plain", __text(s)),
    sse: (items) => __response(200n, "text/event-stream",
      items.map((v) => `data: ${__text(v).replaceAll("\n", "\ndata: ")}\n\n`).join("")),
    escape: (v) => __escapeHtml(__text(v)),
    form: (s) => new Map(new URLSearchParams(s)),
  },
};
const __aliases = {
  ordenar: "sort", ordenar_por: "sort_by", claves: "keys", valores: "values", quitar: "remove", cortar: "slice",
  posicion: "index_of", fallar: "fail", intentar: "attempt", esperar: "wait",
};

for (const [name, fn] of Object.entries(__natives)) __def($0, name, new __Builtin(name, fn), false);
for (const [name, original] of Object.entries(__aliases)) __def($0, name, __get($0, original), false);
for (const [name, members] of Object.entries(__modules)) {
  const module = new Map();
  for (const [key, v] of Object.entries(members)) {
    module.set(key, typeof v === "function" ? new __Builtin(`${name}.${key}`, v) : v);
  }
  // Marks the map as native, so asking for something the browser lacks explains it.
  module.native = name;
  __def($0, name, module, false);
}
for (const name of ["fs", "sqlite"]) __def($0, name, new __Missing(name), false);
