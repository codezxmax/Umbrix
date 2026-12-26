// Node, where a program built with `build --node` runs.
const __fs = require("fs");
const __threads = require("worker_threads");
globalThis.crypto ??= require("crypto").webcrypto;

const __pause = (ms) => { Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms); };
const __slashes = (path) => process.platform === "win32" ? path.replaceAll("\\", "/") : path;

function __writeTo(fd, text) {
  let data = Buffer.from(text);
  while (data.length) {
    try { data = data.subarray(__fs.writeSync(fd, data)); } catch (e) {
      // A closed pipe (`node app.js | head`) is not a crash.
      if (e.code !== "EAGAIN") return;
      __pause(5);
    }
  }
}

// What was read from the standard input after the last line.
let __ahead = Buffer.alloc(0);
function __readLine() {
  const chunk = Buffer.alloc(65536);
  for (;;) {
    const at = __ahead.indexOf(10);
    if (at >= 0) {
      const line = __ahead.toString("utf8", 0, at);
      __ahead = __ahead.subarray(at + 1);
      return line.replace(/\r+$/, "");
    }
    let count = 0;
    try { count = __fs.readSync(0, chunk); } catch (e) {
      if (e.code === "EAGAIN") { __pause(10); continue; }
      if (e.code !== "EOF") __fail(`Error leyendo entrada: ${__systemMessage(e)}`);
    }
    if (!count) {
      const rest = __ahead.toString("utf8");
      __ahead = Buffer.alloc(0);
      return rest.replace(/\r+$/, "");
    }
    __ahead = Buffer.concat([__ahead, chunk.subarray(0, count)]);
  }
}

// Errors of the system with the words the interpreter uses.
function __systemMessage(e) {
  const known = require("util").getSystemErrorMap().get(e.errno)?.[1];
  return known ? `${known[0].toUpperCase()}${known.slice(1)} (os error ${-e.errno})` : e.message;
}
// A function of `fs` that receives a path and explains what went wrong with it.
const __onFile = (name, run, module = "fs") => (path, ...rest) => {
  __want(path, "text", `${module}.${name}`);
  try { return run(path, ...rest); } catch (e) {
    if (e instanceof __Error) throw e;
    const paths = name === "copy" || name === "rename" ? `'${path}', '${rest[0]}'` : `'${path}'`;
    return __fail(`${module}.${name}(${paths}) falló: ${__systemMessage(e)}`);
  }
};
function __readText(path) {
  try { return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(__fs.readFileSync(path)); } catch (e) {
    if (e instanceof TypeError) e.message = "stream did not contain valid UTF-8";
    throw e;
  }
}
const __content = (v, name) => __want(v, "text", `fs.${name}`);
// Writes a file aside and puts it in its place, with who can read the old one.
function __replaceFile(path, text) {
  const real = __fs.existsSync(path) ? __fs.realpathSync(path) : path;
  const old = __fs.statSync(real, { throwIfNoEntry: false });
  const fresh = `${real}.${__hex(__random(8))}.tmp`;
  try {
    __fs.writeFileSync(fresh, text, { flag: "wx", ...(old && { mode: 0o600 }) });
    if (old) {
      // Only an administrator can, and only then it may be of someone else.
      try { __fs.chownSync(fresh, old.uid, old.gid); } catch { /* it stays ours */ }
      __fs.chmodSync(fresh, old.mode);
    }
    __fs.renameSync(fresh, real);
  } catch (e) {
    __fs.rmSync(fresh, { force: true });
    throw e;
  }
}

// Whether a folder is a whole disk, or has the personal or the current one inside.
function __isVital(real, home, cwd) {
  const { parse, relative, isAbsolute } = require("path");
  const holds = (dir) => {
    const way = relative(real, dir);
    return !isAbsolute(way) && way.split(/[\\/]/)[0] !== "..";
  };
  return parse(real).root === real || [home, cwd].some((dir) => dir && holds(dir));
}
function __removeDir(path, everything) {
  if (everything !== true) return __fs.rmdirSync(path);
  // A wrong variable must not wipe a disk or a home folder.
  const real = __fs.realpathSync(path);
  const home = process.env.USERPROFILE ?? process.env.HOME;
  if (__isVital(real, home && __fs.existsSync(home) ? __fs.realpathSync(home) : home, __fs.realpathSync("."))) {
    __fail(`fs.remove_dir('${path}') falló: esa carpeta contiene tu carpeta personal o la actual`);
  }
  return __fs.rmSync(path, { recursive: true });
}
function __walk(dir, out = [], depth = 0) {
  if (depth > 10 || out.length >= 2000) return out;
  let names = [];
  try { names = __fs.readdirSync(dir); } catch { return out; }
  for (const name of names) {
    if ([".git", "target", "node_modules"].includes(name)) continue;
    const path = `${dir.replace(/\/$/, "")}/${name}`;
    if (__fs.statSync(path, { throwIfNoEntry: false })?.isDirectory()) __walk(path, out, depth + 1);
    else out.push(__slashes(path));
  }
  return out;
}
function __list(dir) {
  const entries = __fs.readdirSync(dir).map((name) => {
    const path = `${dir.replace(/\/$/, "")}/${name}`;
    const info = __fs.lstatSync(path);
    return { name, order: name.toLowerCase(), path: __slashes(path), is_dir: info.isDirectory(), size: BigInt(info.size) };
  });
  entries.sort((a, b) => Number(b.is_dir) - Number(a.is_dir) || __textOrder(a.order, b.order));
  return entries.map(({ order, ...shown }) => new Map(Object.entries(shown)));
}
function __stat(path) {
  const info = __fs.statSync(path, { throwIfNoEntry: false });
  return new Map([
    ["name", require("path").basename(path) || path], ["exists", !!info], ["is_dir", !!info?.isDirectory()],
    ["is_file", !!info?.isFile()], ["size", BigInt(info?.size ?? 0)],
  ]);
}
function __runProgram(program, args = [], input = "") {
  const list = args === null ? [] : __want(args, "list", "os.run").map((v) => __text(v));
  const done = require("child_process").spawnSync(__want(program, "text", "os.run"), list, {
    input: input ?? "", maxBuffer: Infinity, windowsHide: true,
  });
  if (done.error) __fail(`No se pudo ejecutar '${program}': ${__systemMessage(done.error)}`);
  return new Map([
    ["codigo", BigInt(done.status ?? -1)], ["salida", done.stdout.toString()], ["error", done.stderr.toString()],
  ]);
}

function __readBytes(path, from, count) {
  if (from === undefined) return new __Bytes(new Uint8Array(__fs.readFileSync(path)));
  const file = __fs.openSync(path, "r");
  try {
    const total = __fs.fstatSync(file).size;
    const start = from < 0n ? Math.max(0, total + Number(from)) : Math.min(total, Number(from));
    const out = new Uint8Array(Math.max(0, Math.min(total - start, count === undefined ? total : Number(count))));
    let at = 0;
    while (at < out.length) {
      const n = __fs.readSync(file, out, at, out.length - at, start + at);
      if (!n) break;
      at += n;
    }
    return new __Bytes(out.subarray(0, at));
  } finally { __fs.closeSync(file); }
}
const __zlib = require("zlib");
const __COMPRESSIONS = {
  zlib: ["deflateSync", "inflateSync"], gzip: ["gzipSync", "gunzipSync"], deflate: ["deflateRawSync", "inflateRawSync"],
};
const __compression = (name) => __COMPRESSIONS[__want(name, "text", "bytes.comprimir")]
  ?? __fail(`Compresión desconocida '${name}': usa "zlib", "gzip" o "deflate"`);
function __compress(v, name = "zlib", level = 6n) {
  if (typeof level !== "bigint" || level < 0n || level > 9n) __fail("El nivel de compresión va de 0 (nada) a 9 (lo máximo)");
  return new __Bytes(new Uint8Array(__zlib[__compression(name)[0]](__loose(v, "bytes.comprimir"), { level: Number(level) })));
}
function __decompress(v, name = "auto", limit = 104857600n) {
  const data = __seen(v, "bytes.descomprimir");
  if (name === "auto" || name === "") {
    name = data[0] === 0x1f && data[1] === 0x8b ? "gzip"
      : (data[0] & 15) === 8 && data[0] >> 4 <= 7 && (data[0] * 256 + data[1]) % 31 === 0 ? "zlib" : "deflate";
  }
  if (typeof limit !== "bigint" || limit < 0n) __fail("El máximo de bytes es un número entero desde 0");
  const read = __zlib[__compression(name)[1]];
  try { return new __Bytes(new Uint8Array(read(data, { maxOutputLength: Math.max(1, Number(limit)) }))); } catch (e) {
    return __fail(e.code === "ERR_BUFFER_TOO_LARGE"
      ? `Al descomprimir pasa de ${limit} bytes, el máximo permitido. Si confías en los datos, pide un máximo mayor`
      : `Los datos comprimidos están dañados: ${e.message}`);
  }
}

const __host = {
  name: "Node",
  // Someone looking at a terminal wants each line as soon as it is written.
  eager: require("tty").isatty(1),
  write: (text) => __writeTo(1, text),
  error: (text, e) => {
    const unexpected = !(e instanceof __Error || e instanceof RangeError);
    __writeTo(2, unexpected ? `${text}${e?.stack ?? ""}\n` : text);
  },
  input: (msg) => { __host.write(msg); return __readLine(); },
  // Only a thread of its own can have the deep stack that recursion has in the interpreter.
  relaunch: () => {
    if (!__threads.isMainThread) return false;
    new __threads.Worker(__filename, { argv: process.argv.slice(2), resourceLimits: { stackSizeMb: 128 } })
      .on("error", (e) => { __writeTo(2, `${e.stack ?? e}\n`); process.exit(1); })
      .on("exit", (code) => process.exit(code));
    return true;
  },
  end: (failed) => process.exit(failed ? 1 : 0),
  // Files of `umbrix` itself, only in programs that ask for them.
  resources: new Map(),
  modules: {
    os: {
      args: () => process.argv.slice(2),
      env: (name) => process.env[__want(name, "text", "os.env")]
        ?? __fail(`La variable de entorno '${name}' no está definida`),
      cwd: () => __slashes(process.cwd()),
      name: () => ({ win32: "windows", darwin: "macos" })[process.platform] ?? process.platform,
      exit: (code = 0n) => { __flush(); process.exit(Number(__num(code, "os.exit"))); },
      run: __runProgram,
    },
    time: { sleep: (ms) => { __flush(); __pause(Math.max(0, __num(ms, "time.sleep"))); } },
    fs: {
      read: __onFile("read", __readText),
      write: __onFile("write", (path, text) => __fs.writeFileSync(path, __content(text, "write"))),
      append: __onFile("append", (path, text) => __fs.appendFileSync(path, __content(text, "append"))),
      replace: __onFile("replace", (path, text) => __replaceFile(path, __content(text, "replace"))),
      exists: (path) => __fs.existsSync(__want(path, "text", "fs.exists")),
      remove: __onFile("remove", (path) => __fs.unlinkSync(path)),
      remove_dir: __onFile("remove_dir", __removeDir),
      list: __onFile("list", __list),
      walk: (path) => __walk(__want(path, "text", "fs.walk")),
      stat: __onFile("stat", __stat),
      mkdir: __onFile("mkdir", (path) => { __fs.mkdirSync(path, { recursive: true }); }),
      copy: __onFile("copy", (from, to) => { __fs.copyFileSync(from, __content(to, "copy")); return BigInt(__fs.statSync(to).size); }),
      rename: __onFile("rename", (from, to) => __fs.renameSync(from, __content(to, "rename"))),
      read_bytes: __onFile("read_bytes", (path) => Array.from(__fs.readFileSync(path), BigInt)),
      write_bytes: __onFile("write_bytes", (path, bytes) => __fs.writeFileSync(path,
        bytes instanceof __Bytes ? bytes.data : Uint8Array.from(__want(bytes, "list", "fs.write_bytes"), (b) => typeof b === "bigint" ? Math.min(255, Math.max(0, Number(b))) : 0))),
    },
    bytes: {
      leer: __onFile("leer", __readBytes, "bytes"),
      escribir: __onFile("escribir", (path, v, atEnd) => {
        (atEnd === true ? __fs.appendFileSync : __fs.writeFileSync)(path, __loose(v, "bytes.escribir"));
      }, "bytes"),
      comprimir: __compress,
      descomprimir: __decompress,
    },
    crypto: { sha256_file: __onFile("sha256_file", (path) => __sha256(__fs.readFileSync(path)), "crypto") },
    umbrix: {
      recurso: (name) => __host.resources.get(name) ?? __fail(`Umbrix no incluye el archivo '${name}'`),
      recursos: () => [...__host.resources.keys()],
      nativas: () => [...__nativeNames],
    },
  },
};
