// The JavaScript side of `usar js "..."`: loads libraries and works on their objects for an
// Umbrix program. See mod.rs for the conversation.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const util = require("node:util");
const vm = require("node:vm");
const { Writable, Readable } = require("node:stream");
const { createRequire } = require("node:module");
const { pathToFileURL } = require("node:url");

const MAX_DEPTH = 100;
const MAX_ITEMS = 50_000_000;
// What a system writes to a pipe in one go, so the output of other programs that share it
// cannot end in the middle of a piece.
const PIECE = 4000;

const pause = new Int32Array(new SharedArrayBuffer(4));

/** Repeats a read or a write that the system could not do yet. */
function insist(work) {
  for (;;) {
    try {
      return work();
    } catch (e) {
      if (e.code === "EOF") return 0;
      if (e.code !== "EAGAIN") throw e;
      Atomics.wait(pause, 0, 0, 1);
    }
  }
}

function readExactly(count) {
  const data = Buffer.allocUnsafe(count);
  let done = 0;
  while (done < count) {
    const got = insist(() => fs.readSync(0, data, done, count - done, null));
    // The program ended without saying it.
    if (!got) process.exit(0);
    done += got;
  }
  return data;
}

const receive = () => JSON.parse(readExactly(parseInt(readExactly(8).toString(), 16)).toString());

const config = receive();

function send(message) {
  const data = Buffer.from(JSON.stringify(message));
  for (let at = 0; at < data.length; at += PIECE) {
    const part = data.subarray(at, at + PIECE);
    const more = at + PIECE < data.length ? "+" : ".";
    const head = config.mark + more + part.length.toString(16).padStart(8, "0");
    const piece = Buffer.concat([Buffer.from(head), part]);
    let done = 0;
    while (done < piece.length) done += insist(() => fs.writeSync(1, piece, done));
  }
}

// What a library shows goes to the program, which shows it in order. The library cannot
// read the keyboard: its input is always empty.
const output = new Writable({
  decodeStrings: false,
  write(chunk, encoding, done) {
    send(["out", typeof chunk === "string" ? chunk : Buffer.from(chunk).toString()]);
    done();
  },
});
Object.defineProperty(process, "stdout", { get: () => output, configurable: true });
Object.defineProperty(process, "stdin", { get: () => Readable.from([]), configurable: true });

class ErrorDeUmbrix extends Error {}
/** A value that Umbrix cannot hold as it is. */
class Unfit extends Error {}
class TooDeep extends Error {}

// Objects that the program refers to: number -> [object, times it was handed over].
const objects = new Map();
const numbers = new Map();
let lastNumber = 0;

function nameOf(x) {
  if (typeof x === "function") return x.name || "function";
  if (typeof x !== "object") return typeof x;
  return Object.getPrototypeOf(x)?.constructor?.name || "Object";
}

function refer(x) {
  let number = numbers.get(x);
  if (number === undefined) {
    number = ++lastNumber;
    numbers.set(x, number);
    objects.set(number, [x, 0]);
  }
  objects.get(number)[1]++;
  let name = "";
  try {
    name = String(nameOf(x));
  } catch {}
  return { o: [number, name] };
}

function release(released) {
  for (const number of released) {
    const entry = objects.get(number);
    if (entry && !--entry[1]) {
      objects.delete(number);
      numbers.delete(entry[0]);
    }
  }
}

const actions = new Map();
let forgotten = [];
const gone = new FinalizationRegistry((number) => {
  forgotten.push(number);
  if (!actions.get(number)?.deref()) actions.delete(number);
});

function action(number) {
  const known = actions.get(number)?.deref();
  if (known) {
    // The program counts each time it hands over an action.
    forgotten.push(number);
    return known;
  }
  const made = function (...args) {
    return callProgram(number, args);
  };
  actions.set(number, new WeakRef(made));
  gone.register(made, number);
  return made;
}

let running = 0;

function callProgram(number, args) {
  if (!running) {
    throw new ErrorDeUmbrix(
      "una acción de Umbrix solo se puede llamar mientras el programa espera una respuesta de JavaScript",
    );
  }
  send(["call", number, args.map(encode), {}]);
  for (;;) {
    const message = receive();
    if (message[1] === "ret") {
      release(message[0]);
      return decode(message[2]);
    }
    if (message[1] === "raise") {
      release(message[0]);
      const error = new ErrorDeUmbrix(message[2]);
      error.number = message[3];
      throw error;
    }
    // The action used JavaScript too.
    answerNow(message);
  }
}

function text(x) {
  if (x.isWellFormed ? !x.isWellFormed() : /\p{Surrogate}/u.test(x)) {
    throw new Unfit("El texto de JavaScript tiene letras que no son Unicode válido");
  }
  return x;
}

function encode(x) {
  try {
    return convert(x, new Set(), { items: 0 }, false);
  } catch (e) {
    if (e instanceof TooDeep || e instanceof RangeError) return refer(x);
    throw e;
  }
}

/** Like encode, for the middle of `a.b().c`: only what has no fields is converted. */
const keep = (x) => (x === null || x === undefined ? null : refer(x));

function isPlain(x) {
  const parent = Object.getPrototypeOf(x);
  return parent === null || parent === Object.prototype || Object.getPrototypeOf(parent) === null;
}

/**
 * The form in which a value travels. `whole` asks for a copy also of what is not plain data,
 * like a Set or the fields of an object of a class.
 */
function convert(x, inPath, count, whole) {
  switch (typeof x) {
    case "undefined":
      return null;
    case "boolean":
      return x;
    case "string":
      return text(x);
    case "number":
      if (Number.isSafeInteger(x)) return Object.is(x, -0) ? { f: "-0" } : x;
      if (Number.isNaN(x)) return { f: "nan" };
      if (!Number.isFinite(x)) return { f: x > 0 ? "inf" : "-inf" };
      // JSON would write 2 ** 60 as if it were an integer, with other digits.
      return Number.isInteger(x) ? { f: String(x) } : x;
    case "bigint":
      if (BigInt.asIntN(64, x) !== x) {
        throw new Unfit(`El entero ${String(x).slice(0, 120)} no cabe en un 'int' de Umbrix`);
      }
      return { i: String(x) };
    case "function":
    case "symbol":
      return refer(x);
  }
  if (x === null) return null;
  if (x instanceof Date) return Number.isNaN(x.getTime()) ? refer(x) : x.toISOString();
  if (x instanceof Uint8Array) {
    return { b: Buffer.from(x.buffer, x.byteOffset, x.byteLength).toString("base64") };
  }
  const isList = Array.isArray(x);
  if (!isList && !whole && !(isPlain(x) && !hasActions(x))) return refer(x);
  if (inPath.has(x) || inPath.size >= MAX_DEPTH) throw new TooDeep();
  inPath.add(x);
  let out;
  if (isList || ArrayBuffer.isView(x)) {
    out = convertItems(Array.from(x), inPath, count, whole);
  } else if (x instanceof Map) {
    const entries = [...x];
    if (!entries.every(([k]) => typeof k === "string" || typeof k === "number")) {
      throw new Unfit("Las claves de un mapa de Umbrix son textos, y este Map tiene otras");
    }
    out = convertEntries(entries.map(([k, v]) => [String(k), v]), inPath, count, whole);
  } else if (typeof x[Symbol.iterator] === "function") {
    out = convertItems([...x], inPath, count, whole);
  } else {
    const data = Object.entries(x).filter(([, v]) => typeof v !== "function");
    out = convertEntries(data, inPath, count, whole);
  }
  inPath.delete(x);
  return out;
}

const hasActions = (x) => {
  const kept = Object.getOwnPropertyDescriptors(x);
  return Object.values(kept).some((d) => typeof d.value === "function" || d.get);
};

function grow(count, items) {
  count.items += items + 1;
  if (count.items > MAX_ITEMS) {
    throw new Unfit("El valor de JavaScript es demasiado grande para copiarlo a Umbrix");
  }
}

function convertItems(items, inPath, count, whole) {
  grow(count, items.length);
  return items.map((i) => convert(i, inPath, count, whole));
}

function convertEntries(entries, inPath, count, whole) {
  grow(count, entries.length);
  return { d: mapOf(entries.map(([k, v]) => [text(k), convert(v, inPath, count, whole)])) };
}

/** An object with these entries, also when one is called `__proto__`. */
function mapOf(entries) {
  const out = {};
  for (const [key, value] of entries) {
    if (key === "__proto__") {
      Object.defineProperty(out, key, { value, enumerable: true, configurable: true, writable: true });
    } else {
      out[key] = value;
    }
  }
  return out;
}

const UNKNOWN = {
  tupla: (v) => decode(v),
  conjunto: (v) => new Set(decode(v)),
  bytes: (v) => Buffer.from(v, "base64"),
  fecha: (v) => {
    const date = new Date(v);
    if (Number.isNaN(date.getTime())) throw new Unfit(`JavaScript no entiende la fecha '${v}'`);
    return date;
  },
};

function decode(x) {
  if (x === null || typeof x !== "object") return x;
  if (Array.isArray(x)) return x.map(decode);
  // Always one entry that says what it is, so data can never pass for something else.
  const [[tag, v]] = Object.entries(x);
  if (tag === "d") return mapOf(Object.entries(v).map(([k, i]) => [k, decode(i)]));
  if (tag === "o") return objects.get(v)[0];
  if (tag === "f") return { nan: NaN, inf: Infinity, "-inf": -Infinity }[v];
  if (tag === "a") return action(v);
  if (UNKNOWN[tag]) return UNKNOWN[tag](v);
  throw new Unfit(`JavaScript no tiene un equivalente de externo.${tag}()`);
}

function load(name) {
  const here = createRequire(path.join(config.base, "umbrix.js"));
  if (name === "globalThis") return globalThis;
  const isFile = name.startsWith("./") || name.startsWith("../");
  let file;
  if (isFile) {
    file = path.resolve(config.base, name);
    if (!fs.existsSync(file)) throw new Unfit(`No existe el archivo de JavaScript '${file}'`);
  } else {
    // Where `npm install -g` leaves things.
    const everyone = process.platform === "win32"
      ? path.join(process.env.APPDATA || "", "npm", "node_modules")
      : path.join(path.dirname(process.execPath), "..", "lib", "node_modules");
    const folders = [...(here.resolve.paths(name) ?? []), ...config.folders, everyone];
    try {
      file = here.resolve(name);
    } catch (e) {
      if (e.code !== "MODULE_NOT_FOUND" && e.code !== "ERR_PACKAGE_PATH_NOT_EXPORTED") throw e;
      try {
        file = here.resolve(name, { paths: folders });
      } catch {
        return importName(name, folders, e);
      }
    }
  }
  try {
    return here(file);
  } catch (e) {
    if (e.code !== "ERR_REQUIRE_ESM" && e.code !== "ERR_REQUIRE_ASYNC_MODULE") throw e;
    return bring(pathToFileURL(file).href);
  }
}

/** Packages that only have a door for `import`. */
async function importName(name, folders, error) {
  const [first, second] = name.split("/");
  const own = first.startsWith("@") ? `${first}/${second}` : first;
  for (const folder of folders) {
    const place = path.join(folder, own, "package.json");
    if (!fs.existsSync(place)) continue;
    const about = JSON.parse(fs.readFileSync(place, "utf8"));
    const door = (d) =>
      typeof d === "string" ? d : d && typeof d === "object" ? door(d.node ?? d.import ?? d.default ?? d["."]) : undefined;
    const exported = name === own ? about.exports?.["."] ?? about.exports : about.exports?.["." + name.slice(own.length)];
    const target = door(exported);
    if (target) return bring(pathToFileURL(path.join(path.dirname(place), target)).href);
  }
  const missing = new Error(error.message.split("\n")[0]);
  missing.missing = own;
  throw missing;
}

/** A module written with `export default` and nothing else is that value. */
function withoutDefault(found) {
  if (!util.types.isModuleNamespaceObject(found)) return found;
  const names = Object.keys(found).filter((n) => n !== "module.exports" && n !== "__esModule");
  return names.length === 1 && names[0] === "default" ? found.default : found;
}

let pieces = 0;

function runCode(code) {
  pieces++;
  const name = pieces > 1 ? `<codigo ${pieces}>` : "<codigo>";
  const module = { exports: {} };
  const made = vm.compileFunction(code, ["exports", "require", "module"], {
    filename: name,
    importModuleDynamically: vm.constants?.USE_MAIN_CONTEXT_DEFAULT_LOADER,
  });
  made(module.exports, createRequire(path.join(config.base, "umbrix.js")), module);
  return module.exports;
}

const isClass = (f) => /^class\b/.test(Function.prototype.toString.call(f));

function invoke(target, name, values, named) {
  const args = values.map(decode);
  // JavaScript has no named arguments: its libraries take an object with the options.
  if (Object.keys(named).length) args.push(mapOf(Object.entries(named).map(([k, v]) => [k, decode(v)])));
  let action = target;
  if (name !== null) {
    action = target[name];
    if (action === undefined && (name === "nuevo" || name === "new") && typeof target === "function") {
      return Reflect.construct(target, args);
    }
  } else if (typeof target !== "function" && typeof target?.default === "function") {
    action = target.default;
  }
  if (typeof action !== "function") {
    const has = name === null || action !== undefined;
    const what = name === null ? "Este objeto" : `'${name}'`;
    throw new Unfit(has ? `${what} de JavaScript no es una función` : `El objeto de JavaScript no tiene '${name}'`);
  }
  if (isClass(action)) return Reflect.construct(action, args);
  try {
    return Reflect.apply(action, name === null ? undefined : target, args);
  } catch (e) {
    // Map, Set, Promise...
    if (e instanceof TypeError && /requires 'new'$/.test(e.message)) return Reflect.construct(action, args);
    throw e;
  }
}

const OPERATIONS = {
  "+": (a, b) => a + b,
  "-": (a, b) => a - b,
  "*": (a, b) => a * b,
  "/": (a, b) => a / b,
  "%": (a, b) => a % b,
  "==": (a, b) => a === b,
  "!=": (a, b) => a !== b,
  "<": (a, b) => a < b,
  "<=": (a, b) => a <= b,
  ">": (a, b) => a > b,
  ">=": (a, b) => a >= b,
};

function show(x) {
  if (typeof x === "string") return x;
  const own = x !== null && typeof x === "object" && typeof x.toString === "function" &&
    x.toString !== Object.prototype.toString && !Array.isArray(x);
  return own ? String(x) : util.inspect(x);
}

function iterate(x) {
  if (x !== null && typeof x?.[Symbol.iterator] === "function") return x[Symbol.iterator]();
  if (typeof x?.next === "function") return x;
  if (typeof x?.[Symbol.asyncIterator] === "function") return x[Symbol.asyncIterator]();
  if (typeof x === "object") return Object.keys(x)[Symbol.iterator]();
  throw new Unfit("El objeto de JavaScript no se puede recorrer");
}

const plainMap = (x) => typeof x === "object" && typeof x[Symbol.iterator] !== "function";

const PAIRS = (x) => (x instanceof Map ? x.entries() : plainMap(x) ? Object.entries(x)[Symbol.iterator]()
  : [...iterate(x)].entries());

function lengthOf(x) {
  const size = x?.length ?? x?.size;
  if (typeof size === "number") return size;
  if (plainMap(x)) return Object.keys(x).length;
  throw new Unfit("El objeto de JavaScript no tiene largo");
}

function number(x) {
  const n = Number(x);
  if (Number.isNaN(n)) throw new Unfit("El objeto de JavaScript no es un número");
  return n;
}

const slice = ([from, to]) => [from ?? 0, to ?? undefined];

/** What a message asks for: the value, and how its result travels. */
function perform(op, args) {
  switch (op) {
    case "get": {
      const [target, name, optional, kept] = args;
      const object = decode(target);
      const found = object[name];
      if (found === undefined && !optional && !(name in Object(object))) {
        throw new Unfit(`El objeto de JavaScript no tiene '${name}'`);
      }
      return [found, kept ? keep : encode];
    }
    case "call": {
      const [target, name, values, named, kept] = args;
      return [invoke(decode(target), name, values, named), kept ? keep : encode];
    }
    case "index": {
      const [target, key, kept] = args;
      const object = decode(target);
      if (key?.corte) return [object.slice(...slice(key.corte)), kept ? keep : encode];
      const at = decode(key);
      const found = object instanceof Map ? object.get(at) : object[at];
      if (found === undefined) throw new Unfit(`El objeto de JavaScript no tiene '${show(at)}'`);
      return [found, kept ? keep : encode];
    }
    case "import":
      return [load(args[0]), (x) => refer(withoutDefault(x))];
    case "set":
      decode(args[0])[args[1]] = decode(args[2]);
      return [null, encode];
    case "put": {
      const object = decode(args[0]);
      if (object instanceof Map) object.set(decode(args[1]), decode(args[2]));
      else object[decode(args[1])] = decode(args[2]);
      return [null, encode];
    }
    case "op":
      return [OPERATIONS[args[0]](decode(args[1]), decode(args[2])), encode];
    case "neg":
      return [-decode(args[0]), encode];
    case "text":
      return [show(decode(args[0])), (x) => x.toWellFormed?.() ?? x];
    case "len":
      return [lengthOf(decode(args[0])), encode];
    case "in": {
      const object = decode(args[0]);
      const x = decode(args[1]);
      if (typeof object.has === "function") return [Boolean(object.has(x)), encode];
      if (typeof object.includes === "function") return [Boolean(object.includes(x)), encode];
      return [Object.hasOwn(object, x), encode];
    }
    case "int":
      return [Math.trunc(number(decode(args[0]))), encode];
    case "float":
      return [number(decode(args[0])), encode];
    case "iter":
      return [iterate(decode(args[0])), refer];
    case "pairs":
      return [PAIRS(decode(args[0])), refer];
    case "copy":
      return [decode(args[0]), copyWhole];
    case "code":
      return [runCode(args[0]), refer];
  }
  throw new Error(`orden desconocida: ${op}`);
}

function copyWhole(x) {
  try {
    return convert(x, new Set(), { items: 0 }, true);
  } catch (e) {
    if (e instanceof TooDeep || e instanceof RangeError) {
      throw new Unfit("El valor de JavaScript se contiene a sí mismo, o está demasiado anidado");
    }
    throw e;
  }
}

/** Where an error happened: the first line of its trace that is not of Node nor from here. */
function placeOf(error) {
  for (const line of String(error?.stack ?? "").split("\n")) {
    const found = /\(?((?:file:|[A-Za-z]:\\|\/|<codigo)[^()]*?):(\d+)(?::\d+)?\)?$/.exec(line);
    if (found && !found[1].startsWith("node:")) return [found[1].replace(/^file:\/\//, ""), Number(found[2])];
  }
  return [null, null];
}

function explain(error) {
  if (error instanceof Unfit) return ["err", error.message, null, null, 0, null, true];
  const isError = error instanceof Error || util.types.isNativeError(error);
  const said = isError ? `${error.name}: ${error.message}` : show(error);
  const [file, line] = placeOf(error);
  let missing = error?.missing ?? null;
  if (/MODULE_NOT_FOUND$/.test(error?.code) && !missing) {
    missing = /^Cannot find (?:module|package) '((?:@[^/']+\/)?[^./'][^/']*)/.exec(error.message)?.[1] ?? null;
  }
  const clean = said.toWellFormed?.() ?? said;
  return ["err", clean.split("\nRequire stack")[0], file, line, error?.number ?? 0, missing, false];
}

function reply(message) {
  running--;
  if (forgotten.length) send(["free", forgotten.splice(0)]);
  send(message);
}

/** The answer to a message, or a promise when it takes time. */
function start(message) {
  const [released, op, ...args] = message;
  release(released);
  running++;
  if (op !== "next") return perform(op, args);
  const step = decode(args[0]).next();
  const read = (s) => (s.done ? [null, () => END] : [s.value, encode]);
  return typeof step?.then === "function" ? [step, (s) => { const [v, how] = read(s); return how(v); }] : read(step);
}

const END = Symbol("end");
const finish = (value, how) => {
  const done = how(value);
  return done === END ? ["end"] : ["ok", done];
};

/** Attends a message from inside another one, when there is no way to wait. */
function answerNow(message) {
  let answer;
  try {
    const [value, how] = start(message);
    if (typeof value?.then === "function") {
      throw new Unfit("Una acción llamada por JavaScript no puede esperar un resultado que tarda (una promesa)");
    }
    answer = finish(value, how);
  } catch (e) {
    answer = explain(e);
  }
  reply(answer);
}

async function attend() {
  send(["ready", process.versions.node, process.execPath]);
  for (;;) {
    const message = receive();
    if (message[1] === "end") break;
    let answer;
    try {
      const [value, how] = start(message);
      answer = finish(typeof value?.then === "function" ? await value : value, how);
    } catch (e) {
      answer = explain(e);
    }
    reply(answer);
  }
  process.exit(process.exitCode ?? 0);
}

process.on("exit", () => {
  try {
    send(["bye"]);
  } catch {}
});
// A mistake in something that the library does on its own does not end the program.
for (const kind of ["unhandledRejection", "uncaughtException"]) {
  process.on(kind, (e) => fs.writeSync(2, `[JavaScript] ${show(e?.stack ?? e)}\n`));
}
attend();
