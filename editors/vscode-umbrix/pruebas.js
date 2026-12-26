// Prueba la extensión sin VS Code, con un `umbrix` de verdad:
//   node pruebas.js ruta/a/umbrix
// La ejecuta también `cargo test` si Node.js está instalado.
const assert = require("assert");
const fs = require("fs");
const Module = require("module");
const os = require("os");
const path = require("path");
const { pathToFileURL, fileURLToPath } = require("url");

// ---------- Un VS Code de juguete ----------

class Position {
  constructor(line, character) {
    Object.assign(this, { line, character });
  }
  translate(lines, characters) {
    return new Position(this.line + lines, this.character + characters);
  }
}
class Range {
  constructor(a, b, c, d) {
    const points = typeof a === "number" ? [new Position(a, b), new Position(c, d)] : [a, b];
    [this.start, this.end] = points;
  }
}
const record = (...names) =>
  class {
    constructor(...values) {
      names.forEach((name, i) => (this[name] = values[i]));
    }
  };
class Uri {
  constructor(text) {
    this.text = text;
    this.scheme = text.split(":")[0];
    this.fsPath = this.scheme === "file" ? fileURLToPath(text) : text;
  }
  static parse(text) {
    return new Uri(text);
  }
  toString() {
    return this.text;
  }
}
class Event {
  constructor() {
    this.listeners = new Set();
    this.on = (f) => {
      this.listeners.add(f);
      return { dispose: () => this.listeners.delete(f) };
    };
  }
  fire(value) {
    [...this.listeners].forEach((f) => f(value));
  }
}

const events = Object.fromEntries(
  ["open", "close", "change", "save", "config"].map((name) => [name, new Event()])
);
const providers = {};
const commands = {};
const messages = [];
const sent = [];
const errors = new Map();
const umbrix = path.resolve(process.argv[2]);
const settings = { ruta: umbrix };
const provider = (kind) => (_language, value) => {
  providers[kind] = value;
  return { dispose: () => delete providers[kind] };
};
// Con su nombre completo: Windows puede dar uno abreviado, como RUNNER~1.
const folder = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), "umbrix ext ")));
const uriOf = (name) => new Uri(pathToFileURL(path.join(folder, name)).toString());

class WorkspaceEdit {
  constructor() {
    this.changes = [];
  }
  set(uri, edits) {
    this.changes.push([uri, edits]);
  }
}
const vscode = {
  Position,
  Range,
  Uri,
  WorkspaceEdit,
  Location: record("uri", "range"),
  Hover: record("contents", "range"),
  TextEdit: record("range", "newText"),
  MarkdownString: record("value"),
  SnippetString: record("value"),
  Diagnostic: record("range", "message", "severity"),
  DiagnosticRelatedInformation: record("location", "message"),
  CompletionItem: record("label", "kind"),
  CompletionList: record("items", "isIncomplete"),
  DocumentHighlight: record("range"),
  DocumentSymbol: record("name", "detail", "kind", "range", "selectionRange"),
  SignatureHelp: record(),
  SignatureInformation: record("label", "documentation"),
  ParameterInformation: record("label"),
  CodeAction: record("title", "kind"),
  CodeActionKind: { QuickFix: "quickfix" },
  CompletionItemKind: { Function: 2, Module: 8, Keyword: 13, Snippet: 14, Constant: 20 },
  DiagnosticSeverity: { Error: 0 },
  ProcessExecution: record("process", "args", "options"),
  Task: record("definition", "scope", "name", "source", "execution"),
  TaskScope: { Workspace: 2 },
  DebugAdapterExecutable: record("command", "args"),
  debug: {
    startDebugging: async (_folder, config) => sent.push(["debug", config.program]),
    registerDebugConfigurationProvider: (_type, p) => ((providers.configuration = p), { dispose() {} }),
    registerDebugAdapterDescriptorFactory: (_type, p) => ((providers.adapter = p), { dispose() {} }),
  },
  tasks: { executeTask: async ({ execution }) => sent.push([execution.process, ...execution.args]) },
  commands: {
    registerCommand: (name, f) => ((commands[name] = f), { dispose() {} }),
    executeCommand: async (name) => sent.push(name),
  },
  languages: {
    createDiagnosticCollection: () => ({
      set: (uri, list) => errors.set(uri.toString(), list),
      delete: (uri) => errors.delete(uri.toString()),
      clear: () => errors.clear(),
      dispose() {},
    }),
    registerCompletionItemProvider: provider("completion"),
    registerHoverProvider: provider("hover"),
    registerDefinitionProvider: provider("definition"),
    registerReferenceProvider: provider("references"),
    registerDocumentHighlightProvider: provider("highlight"),
    registerDocumentSymbolProvider: provider("symbols"),
    registerRenameProvider: provider("rename"),
    registerSignatureHelpProvider: provider("signature"),
    registerDocumentFormattingEditProvider: provider("format"),
    registerCodeActionsProvider: provider("actions"),
  },
  window: {
    activeTextEditor: null,
    showErrorMessage: (text) => messages.push(text),
    showWarningMessage: (text) => messages.push(text),
  },
  workspace: {
    textDocuments: [],
    workspaceFolders: [{ uri: uriOf("") }],
    getConfiguration: () => ({ get: (key) => settings[key] }),
    getWorkspaceFolder: () => vscode.workspace.workspaceFolders[0],
    createFileSystemWatcher: () => ({
      onDidChange: () => ({ dispose() {} }),
      onDidCreate: () => ({ dispose() {} }),
      onDidDelete: () => ({ dispose() {} }),
      dispose() {},
    }),
    onDidOpenTextDocument: events.open.on,
    onDidCloseTextDocument: events.close.on,
    onDidChangeTextDocument: events.change.on,
    onDidSaveTextDocument: events.save.on,
    onDidChangeConfiguration: events.config.on,
  },
};

class Document {
  constructor(name, text) {
    this.uri = uriOf(name);
    this.languageId = "umbrix";
    this.version = 1;
    this.text = text;
    fs.writeFileSync(this.uri.fsPath, text);
  }
  getText() {
    return this.text;
  }
  lineAt(position) {
    return { text: this.text.split("\n")[position.line] };
  }
  getWordRangeAtPosition() {
    return undefined;
  }
  async save() {
    fs.writeFileSync(this.uri.fsPath, this.text);
    events.save.fire(this);
  }
  /** Cambia una parte, como quien escribe. */
  replace(from, to) {
    const start = this.text.indexOf(from);
    assert(start >= 0, from);
    const place = (offset) => {
      const lines = this.text.slice(0, offset).split("\n");
      return new Position(lines.length - 1, lines.at(-1).length);
    };
    const range = new Range(place(start), place(start + from.length));
    this.text = this.text.slice(0, start) + to + this.text.slice(start + from.length);
    this.version++;
    events.change.fire({ document: this, contentChanges: [{ range, text: to }] });
  }
  at(text, inside = 1) {
    const lines = this.text.slice(0, this.text.indexOf(text) + inside).split("\n");
    return new Position(lines.length - 1, lines.at(-1).length);
  }
}

// ---------- Pruebas ----------

// Los procesos que inicia la extensión, para poder tumbarlos.
const processes = [];
const childProcess = require("child_process");
const { spawn, execFile } = childProcess;
childProcess.spawn = (...args) => {
  processes.push(spawn(...args));
  return processes.at(-1);
};
// Y los que revisan un archivo cuando no hay servidor.
const reviews = [];
childProcess.execFile = (...args) => {
  reviews.push(execFile(...args));
  return reviews.at(-1);
};

const original = Module._load;
Module._load = (name, ...rest) => (name === "vscode" ? vscode : original(name, ...rest));
const extension = require("./extension.js");

async function until(what, check) {
  const limit = Date.now() + 20000;
  while (!check()) {
    assert(Date.now() < limit, `no ocurrió: ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}
const token = { onCancellationRequested() {} };

async function main() {
  const util = new Document("util.urx", "# Saluda a alguien.\naccion saludar(quien: text) -> text => \"🚀 {quien}\"\n");
  const doc = new Document("a ñ $(b) `c`.urx", "usar \"util\"\ndecir saludar(\"Ana\")\ndecir saludra(\"Leo\")\n");
  vscode.workspace.textDocuments.push(doc);
  vscode.window.activeTextEditor = { document: doc };
  const context = { subscriptions: [] };
  const found = () => errors.get(doc.uri.toString()) || [];

  await extension.activate(context);
  await until("errores al abrir", () => found().length === 1);
  assert.match(found()[0].message, /saludra.*\n.*saludar/);
  assert.strictEqual(found()[0].severity, 0);
  assert.strictEqual(found()[0].range.start.line, 2);

  const hover = await providers.hover.provideHover(doc, doc.at("saludar"), token);
  assert.match(hover.contents.value, /Saluda a alguien/);
  const target = await providers.definition.provideDefinition(doc, doc.at("saludar"), token);
  assert.strictEqual(target.uri.fsPath, util.uri.fsPath);
  assert.strictEqual(target.range.start.line, 1);

  const actions = await providers.actions.provideCodeActions(
    doc,
    new Range(doc.at("saludra"), doc.at("saludra")),
    { diagnostics: found() },
    token
  );
  assert.strictEqual(actions[0].title, "Cambiar por 'saludar'");
  assert.strictEqual(actions[0].edit.changes[0][1][0].newText, "saludar");

  doc.replace("saludra", "saludar");
  await until("errores corregidos", () => found().length === 0);

  const list = await providers.completion.provideCompletionItems(doc, doc.at("saludar", 3), token);
  const item = list.items.find((i) => i.label === "saludar");
  assert.strictEqual(item.kind, vscode.CompletionItemKind.Function);
  const help = await providers.signature.provideSignatureHelp(doc, doc.at("saludar(", 8), token);
  assert.strictEqual(help.activeParameter, 0);

  const edit = await providers.rename.provideRenameEdits(doc, doc.at("saludar"), "hola", token);
  assert.deepStrictEqual(edit.changes.map(([, edits]) => edits.length).sort(), [1, 2]);
  await assert.rejects(
    providers.rename.prepareRename(doc, doc.at("usar"), token),
    /palabra de Umbrix/
  );
  const symbols = await providers.symbols.provideDocumentSymbols(util, token).catch(() => null);
  assert.strictEqual(symbols, null, "util.urx no está abierto");
  events.open.fire(util);
  assert.strictEqual((await providers.symbols.provideDocumentSymbols(util, token))[0].name, "saludar");
  const uses = await providers.references.provideReferences(util, util.at("saludar"), { includeDeclaration: false }, token);
  assert.strictEqual(uses.length, 2);

  await commands["umbrix.formatFile"]();
  await commands["umbrix.runFile"]();
  assert.deepStrictEqual(sent, ["editor.action.formatDocument", [umbrix, "run", doc.uri.fsPath]]);

  // Sin configurar, es el del PATH y nunca uno que venga con el proyecto.
  const { PATH } = process.env;
  fs.copyFileSync(umbrix, path.join(folder, path.basename(umbrix)));
  process.env.PATH = ["", ".", path.dirname(umbrix), PATH].join(path.delimiter);
  settings.ruta = "";
  await commands["umbrix.testFile"]();
  assert.deepStrictEqual(sent.at(-1), [umbrix, "test", doc.uri.fsPath]);
  settings.ruta = umbrix;
  process.env.PATH = PATH;

  // Depurar: sin configuración se usa el programa abierto, y el adaptador responde.
  await commands["umbrix.debugFile"]();
  assert.deepStrictEqual(sent.pop(), ["debug", doc.uri.fsPath]);
  const configuration = providers.configuration.resolveDebugConfiguration(undefined, {});
  assert.strictEqual(configuration.program, doc.uri.fsPath);
  const adapter = await providers.adapter.createDebugAdapterDescriptor();
  assert.deepStrictEqual(adapter.args, ["dap"]);
  const hello = JSON.stringify({ seq: 1, type: "request", command: "initialize", arguments: {} });
  const { stdout } = childProcess.spawnSync(adapter.command, adapter.args, {
    input: `Content-Length: ${hello.length}\r\n\r\n${hello}`,
    encoding: "utf8",
  });
  assert.match(stdout, /"supportsConditionalBreakpoints":true/);

  // Si se borra el texto y se escribe otra cosa a la vez, todo llega en orden.
  doc.replace(doc.text, "fijo 🚀");
  doc.replace("🚀", "x = 1\ndecir y");
  await until("error nuevo", () => found().some((e) => e.message.includes("'y'")));

  // Una caída del servidor no deja al editor sin ayuda.
  processes.at(-1).kill("SIGKILL");
  await until("otro servidor", () => processes.length === 2);
  doc.replace("decir y", "decir y2");
  await until("respuesta tras la caída", () => found().some((e) => e.message.includes("'y2'")));
  await commands["umbrix.restart"]();
  errors.clear();
  assert.deepStrictEqual(messages, []);
  doc.replace("decir y2", "decir zz");
  await until("respuesta tras reiniciar", () => found().some((e) => e.message.includes("'zz'")));

  // Un Umbrix anterior no conoce `lsp`: termina enseguida, como Node con ese argumento.
  settings.ruta = process.execPath;
  events.config.fire({ affectsConfiguration: (key) => key === "umbrix.ruta" });
  await until("aviso", () => messages.length === 1);
  assert(!providers.hover, "sin servidor no hay ayuda al pasar el ratón");
  const basic = providers.completion.provideCompletionItems(doc, new Position(0, 0));
  assert(basic.some((i) => i.label === "ordenar") && basic.some((i) => i.label === "contrato"));
  // Ni siquiera hay un Umbrix instalado.
  settings.ruta = path.join(folder, "no-existe");
  events.config.fire({ affectsConfiguration: () => true });
  await until("segundo aviso", () => messages.length === 2);

  await extension.deactivate();
  // Windows no deja borrar la carpeta mientras algún proceso trabaja en ella.
  const isRunning = (p) => p.pid && p.exitCode === null && p.signalCode === null;
  await until("todo termina", () => ![...processes, ...reviews].some(isRunning));
  fs.rmSync(folder, { recursive: true, maxRetries: 20, retryDelay: 100 });
  console.log("extensión: correcto");
}

main().then(
  () => process.exit(0),
  (e) => {
    console.error(e);
    process.exit(1);
  }
);
