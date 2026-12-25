const vscode = require("vscode");
const fs = require("fs");
const os = require("os");
const path = require("path");
const { execFile, spawn } = require("child_process");

// Nombres y firmas de las funciones nativas ("", "math", "fs"...) y de cada módulo std.
// Se genera desde el código de Umbrix: ver CONTRIBUTING.md. Solo se usa cuando el Umbrix
// instalado es anterior a `umbrix lsp`.
const CATALOG = require("./completions.json");

const KEYWORDS = [
  ["fijo", "def", "Valor que no cambia"],
  ["dato", "var", "Valor que puede cambiar"],
  ["accion", "act", "Declara una acción (función)"],
  ["dar", "give", "Devuelve un resultado"],
  ["decir", "say", "Muestra en pantalla"],
  ["si", "when", "Condición"],
  ["sino", "else", "Rama alternativa"],
  ["segun", "match", "Elige entre varios casos"],
  ["bucle", "loop", "Repite"],
  ["en", "in", "Recorre una lista, un mapa o un rango"],
  ["paso", "step", "Cuánto avanza un rango en cada vuelta"],
  ["mientras", "while", "Repite mientras se cumpla"],
  ["parar", "stop", "Termina el bucle"],
  ["seguir", "skip", "Pasa a la siguiente vuelta"],
  ["intentar", "try", "Sigue en 'si_falla' si algo falla"],
  ["si_falla", "or", "Valor de rescate si hay un error"],
  ["estructura", "shape", "Declara una estructura"],
  ["contrato", "contract", "Acciones que deben tener otras estructuras"],
  ["opciones", "enum", "Declara un conjunto de opciones"],
  ["usar", "use", "Importa un módulo"],
  ["como", "as", "Da nombre a un módulo importado"],
  ["externo", "extern", "Declara funciones de una biblioteca de C"],
  ["paralelo", "spawn", "Ejecuta en segundo plano"],
  ["puente", "bridge", "Ejecuta código de otro lenguaje"],
  ["verdadero", "true", "Valor lógico"],
  ["falso", "false", "Valor lógico"],
  ["nulo", "null", "La falta de un valor"],
];

const SNIPPETS = [
  ["accion", "Acción con bloque", "accion ${1:nombre}(${2:x: int}) -> ${3:int} {\n\t$0\n}"],
  ["accion corta", "Acción de una línea", "accion ${1:nombre}(${2:x: int}) => $0"],
  ["si", "Condición", "si ${1:condicion} {\n\t$0\n}"],
  ["si sino", "Condición con alternativa", "si ${1:condicion} {\n\t$2\n} sino {\n\t$0\n}"],
  ["bucle en", "Recorrer una lista", "bucle ${1:item} en ${2:lista} {\n\t$0\n}"],
  ["bucle rango", "Contar", "bucle ${1:i} en ${2:1}..=${3:10} {\n\t$0\n}"],
  ["bucle clave valor", "Recorrer un mapa", "bucle ${1:clave}, ${2:valor} en ${3:mapa} {\n\t$0\n}"],
  ["bucle mientras", "Repetir mientras se cumpla", "bucle mientras ${1:condicion} {\n\t$0\n}"],
  ["segun", "Elegir entre casos", "segun ${1:valor} {\n\t${2:caso} => $3\n\t_ => $0\n}"],
  ["intentar", "Seguir aunque algo falle", "intentar {\n\t$1\n} si_falla ${2:motivo} {\n\t$0\n}"],
  ["estructura", "Estructura con campos", "estructura ${1:Nombre} {\n\t${2:campo}: ${3:text},$0\n}"],
  ["contrato", "Acciones que otras estructuras deben tener", "contrato ${1:Nombre} {\n\taccion ${2:metodo}(self) -> ${3:text}$0\n}"],
  ["opciones", "Conjunto de opciones", "opciones ${1:Estado} { ${2:Activo}, ${3:Inactivo} }$0"],
  ["opciones con datos", "Opciones que llevan datos", "opciones ${1:Figura} {\n\t${2:Circulo}(${3:radio: float}),\n\t${4:Punto}$0\n}"],
];

/**
 * El programa `umbrix`, con su ruta completa: el del PATH, salvo que se configure otro. Con solo
 * el nombre, Windows ejecutaría antes el que hubiera en la carpeta del proyecto.
 */
function program() {
  const isWindows = process.platform === "win32";
  const chosen = vscode.workspace.getConfiguration("umbrix").get("ruta") || "umbrix";
  if (path.isAbsolute(chosen)) return chosen;
  const name = isWindows && !path.extname(chosen) ? `${chosen}.exe` : chosen;
  // Donde lo dejan los instaladores, aunque VS Code se haya abierto antes.
  const installed = isWindows
    ? path.join(process.env.LOCALAPPDATA || os.homedir(), "Umbrix", "bin")
    : path.join(os.homedir(), ".umbrix", "bin");
  const folders = (process.env.PATH || "").split(path.delimiter).filter((f) => path.isAbsolute(f));
  const places = [...folders, installed].map((folder) => path.join(folder, name));
  return places.find((place) => fs.existsSync(place)) || places[places.length - 1];
}

// ---------- Conexión con `umbrix lsp` ----------

/** Habla con un proceso mediante mensajes JSON-RPC precedidos por su largo. */
class Connection {
  constructor(command, args, options, onEnd) {
    this.pending = new Map();
    this.handlers = new Map();
    this.next = 1;
    this.open = true;
    this.onEnd = onEnd;
    this.buffer = Buffer.alloc(0);
    this.child = spawn(command, args, { ...options, stdio: ["pipe", "pipe", "ignore"] });
    const end = () => {
      if (!this.open) return;
      this.open = false;
      for (const { reject } of this.pending.values()) reject(new Error("El servidor terminó"));
      this.pending.clear();
      this.onEnd();
    };
    this.child.on("error", end);
    this.child.on("exit", end);
    this.child.stdin.on("error", end);
    this.child.stdout.on("data", (data) => this.receive(data));
  }

  receive(data) {
    this.buffer = Buffer.concat([this.buffer, data]);
    for (;;) {
      const split = this.buffer.indexOf("\r\n\r\n");
      if (split < 0) return;
      const length = /content-length:\s*(\d+)/i.exec(this.buffer.toString("ascii", 0, split));
      const end = split + 4 + Number(length ? length[1] : 0);
      if (this.buffer.length < end) return;
      const body = this.buffer.toString("utf8", split + 4, end);
      this.buffer = this.buffer.subarray(end);
      try {
        this.attend(JSON.parse(body));
      } catch (e) {
        console.error("umbrix lsp:", e);
      }
    }
  }

  attend(message) {
    if (message.method) {
      const handler = this.handlers.get(message.method);
      if (handler) handler(message.params);
      return;
    }
    const waiting = this.pending.get(message.id);
    if (!waiting) return;
    this.pending.delete(message.id);
    if (message.error) waiting.reject(Object.assign(new Error(message.error.message), message.error));
    else waiting.resolve(message.result);
  }

  send(message) {
    if (!this.open) return;
    const body = Buffer.from(JSON.stringify({ jsonrpc: "2.0", ...message }), "utf8");
    this.child.stdin.write(Buffer.concat([Buffer.from(`Content-Length: ${body.length}\r\n\r\n`), body]));
  }

  notify(method, params) {
    this.send({ method, params });
  }

  request(method, params, token) {
    if (!this.open) return Promise.reject(new Error("El servidor terminó"));
    const id = this.next++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.send({ id, method, params });
      if (token) {
        token.onCancellationRequested(() => {
          if (this.pending.has(id)) this.notify("$/cancelRequest", { id });
        });
      }
    });
  }

  async stop() {
    if (!this.open) return;
    // Que termine ahora no es una caída.
    this.onEnd = () => {};
    const done = new Promise((resolve) => this.child.once("exit", resolve));
    await Promise.race([this.request("shutdown", null).catch(() => {}), wait(1000)]);
    this.notify("exit", null);
    await Promise.race([done, wait(1000)]);
    this.open = false;
    this.child.kill();
  }
}

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// ---------- Del protocolo a VS Code ----------

const toRange = (r) =>
  new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character);
const fromPosition = (p) => ({ line: p.line, character: p.character });
const fromRange = (r) => ({ start: fromPosition(r.start), end: fromPosition(r.end) });
const toEdit = (e) => new vscode.TextEdit(toRange(e.range), e.newText);
const toLocation = (l) => new vscode.Location(vscode.Uri.parse(l.uri), toRange(l.range));
const toMarkdown = (content) => new vscode.MarkdownString(content.value);

function toDiagnostic(d) {
  // Las gravedades y los tipos se numeran desde 1 en el protocolo y desde 0 en VS Code.
  const out = new vscode.Diagnostic(toRange(d.range), d.message, d.severity - 1);
  out.source = d.source;
  if (d.tags) out.tags = d.tags;
  if (d.relatedInformation) {
    out.relatedInformation = d.relatedInformation.map(
      (r) => new vscode.DiagnosticRelatedInformation(toLocation(r.location), r.message)
    );
  }
  return out;
}

function toCompletion(item) {
  const label = item.labelDetails ? { label: item.label, ...item.labelDetails } : item.label;
  const out = new vscode.CompletionItem(label, item.kind - 1);
  out.detail = item.detail;
  out.sortText = item.sortText;
  if (item.filterText) out.filterText = item.filterText;
  if (item.documentation) out.documentation = toMarkdown(item.documentation);
  if (item.insertText) {
    out.insertText =
      item.insertTextFormat === 2 ? new vscode.SnippetString(item.insertText) : item.insertText;
  }
  if (item.textEdit) {
    out.range = toRange(item.textEdit.range);
    out.insertText = item.textEdit.newText;
  }
  if (item.additionalTextEdits) out.additionalTextEdits = item.additionalTextEdits.map(toEdit);
  return out;
}

function toWorkspaceEdit(edit) {
  const out = new vscode.WorkspaceEdit();
  for (const [uri, edits] of Object.entries(edit.changes || {})) {
    out.set(vscode.Uri.parse(uri), edits.map(toEdit));
  }
  return out;
}

function toSymbol(s) {
  const out = new vscode.DocumentSymbol(
    s.name,
    "",
    s.kind - 1,
    toRange(s.range),
    toRange(s.selectionRange)
  );
  out.children = (s.children || []).map(toSymbol);
  return out;
}

function toSignature(help) {
  const out = new vscode.SignatureHelp();
  out.activeSignature = help.activeSignature;
  out.activeParameter = help.activeParameter;
  out.signatures = help.signatures.map((s) => {
    const signature = new vscode.SignatureInformation(
      s.label,
      s.documentation && toMarkdown(s.documentation)
    );
    signature.parameters = s.parameters.map((p) => new vscode.ParameterInformation(p.label));
    return signature;
  });
  return out;
}

// ---------- Cliente ----------

const isUmbrix = (document) => document.languageId === "umbrix";
const LANGUAGE = { language: "umbrix" };

/** Mantiene en marcha `umbrix lsp` y ofrece a VS Code lo que responde. */
class Client {
  constructor(collection) {
    this.collection = collection;
    this.connection = null;
    this.providers = [];
    this.restarts = [];
    this.stopping = false;
  }

  /** Dice si el Umbrix instalado tiene servidor. */
  async start() {
    const folder = (vscode.workspace.workspaceFolders || [])[0];
    const cwd = folder && folder.uri.scheme === "file" ? folder.uri.fsPath : undefined;
    let ready = false;
    const connection = new Connection(program(), ["lsp"], { cwd }, () => {
      if (ready && !this.stopping) this.restart();
    });
    this.connection = connection;
    connection.handlers.set("textDocument/publishDiagnostics", (p) =>
      this.collection.set(vscode.Uri.parse(p.uri), p.diagnostics.map(toDiagnostic))
    );
    try {
      // Las versiones anteriores terminan aquí: no conocen la orden.
      await Promise.race([
        connection.request("initialize", {
          processId: process.pid,
          rootUri: folder ? folder.uri.toString() : null,
          capabilities: {
            textDocument: {
              completion: { completionItem: { snippetSupport: true } },
              signatureHelp: {
                signatureInformation: { parameterInformation: { labelOffsetSupport: true } },
              },
            },
          },
        }),
        wait(15000).then(() => Promise.reject(new Error("Sin respuesta"))),
      ]);
    } catch {
      connection.onEnd = () => {};
      connection.open = false;
      connection.child.kill();
      return false;
    }
    ready = true;
    connection.notify("initialized", {});
    vscode.workspace.textDocuments.filter(isUmbrix).forEach((d) => this.opened(d));
    if (!this.providers.length) this.providers = this.register();
    return true;
  }

  /** Si el servidor se cae vuelve a empezar, salvo que se caiga una y otra vez. */
  async restart() {
    const now = Date.now();
    this.restarts = this.restarts.filter((t) => now - t < 60000);
    this.restarts.push(now);
    if (this.restarts.length > 4) {
      vscode.window.showWarningMessage(
        "El servidor de Umbrix se cerró varias veces. Usa 'Umbrix: Reiniciar ayuda del editor' para volver a intentarlo."
      );
      return;
    }
    await wait(300);
    if (!this.stopping) await this.start();
  }

  async stop() {
    this.stopping = true;
    this.providers.forEach((p) => p.dispose());
    this.providers = [];
    this.collection.clear();
    if (this.connection) await this.connection.stop();
  }

  opened(document) {
    this.connection.notify("textDocument/didOpen", {
      textDocument: {
        uri: document.uri.toString(),
        languageId: "umbrix",
        version: document.version,
        text: document.getText(),
      },
    });
  }

  register() {
    const ask = async (method, document, params, token) => {
      try {
        return await this.connection.request(
          `textDocument/${method}`,
          { textDocument: { uri: document.uri.toString() }, ...params },
          token
        );
      } catch (e) {
        // Cancelada, o el servidor está volviendo a empezar.
        if (e.code === -32800 || !this.connection.open) return null;
        throw e;
      }
    };
    const at = (position) => ({ position: fromPosition(position) });
    const languages = vscode.languages;
    const notify = (method, params) => this.connection.notify(method, params);
    const id = (document) => ({ uri: document.uri.toString() });
    const watcher = vscode.workspace.createFileSystemWatcher("**/*.urx");
    const touched = (uri) =>
      notify("workspace/didChangeWatchedFiles", { changes: [{ uri: uri.toString(), type: 2 }] });

    return [
      watcher,
      watcher.onDidChange(touched),
      watcher.onDidCreate(touched),
      watcher.onDidDelete(touched),
      vscode.workspace.onDidOpenTextDocument((d) => isUmbrix(d) && this.opened(d)),
      vscode.workspace.onDidCloseTextDocument(
        (d) => isUmbrix(d) && notify("textDocument/didClose", { textDocument: id(d) })
      ),
      vscode.workspace.onDidChangeTextDocument((e) => {
        if (!isUmbrix(e.document) || !e.contentChanges.length) return;
        notify("textDocument/didChange", {
          textDocument: { ...id(e.document), version: e.document.version },
          contentChanges: e.contentChanges.map((c) => ({ range: fromRange(c.range), text: c.text })),
        });
      }),
      languages.registerCompletionItemProvider(
        LANGUAGE,
        {
          async provideCompletionItems(document, position, token) {
            const found = await ask("completion", document, at(position), token);
            if (!found) return null;
            const items = (found.items || found).map(toCompletion);
            return new vscode.CompletionList(items, Boolean(found.isIncomplete));
          },
        },
        ".",
        '"',
        "/"
      ),
      languages.registerHoverProvider(LANGUAGE, {
        async provideHover(document, position, token) {
          const found = await ask("hover", document, at(position), token);
          return found && new vscode.Hover(toMarkdown(found.contents), toRange(found.range));
        },
      }),
      languages.registerDefinitionProvider(LANGUAGE, {
        async provideDefinition(document, position, token) {
          const found = await ask("definition", document, at(position), token);
          return found && toLocation(found);
        },
      }),
      languages.registerReferenceProvider(LANGUAGE, {
        async provideReferences(document, position, context, token) {
          const params = { ...at(position), context };
          return ((await ask("references", document, params, token)) || []).map(toLocation);
        },
      }),
      languages.registerDocumentHighlightProvider(LANGUAGE, {
        async provideDocumentHighlights(document, position, token) {
          const found = (await ask("documentHighlight", document, at(position), token)) || [];
          return found.map((h) => new vscode.DocumentHighlight(toRange(h.range)));
        },
      }),
      languages.registerDocumentSymbolProvider(LANGUAGE, {
        async provideDocumentSymbols(document, token) {
          return ((await ask("documentSymbol", document, {}, token)) || []).map(toSymbol);
        },
      }),
      languages.registerRenameProvider(LANGUAGE, {
        async prepareRename(document, position, token) {
          const found = await ask("prepareRename", document, at(position), token);
          return found && { range: toRange(found.range), placeholder: found.placeholder };
        },
        async provideRenameEdits(document, position, newName, token) {
          const found = await ask("rename", document, { ...at(position), newName }, token);
          return found && toWorkspaceEdit(found);
        },
      }),
      languages.registerSignatureHelpProvider(
        LANGUAGE,
        {
          async provideSignatureHelp(document, position, token) {
            const found = await ask("signatureHelp", document, at(position), token);
            return found && toSignature(found);
          },
        },
        { triggerCharacters: ["(", ","], retriggerCharacters: [")"] }
      ),
      languages.registerDocumentFormattingEditProvider(LANGUAGE, {
        async provideDocumentFormattingEdits(document, _options, token) {
          return ((await ask("formatting", document, {}, token)) || []).map(toEdit);
        },
      }),
      languages.registerCodeActionsProvider(
        LANGUAGE,
        {
          async provideCodeActions(document, range, context, token) {
            const params = { range: fromRange(range), context: { diagnostics: [] } };
            const found = (await ask("codeAction", document, params, token)) || [];
            return found.map((a) => {
              const action = new vscode.CodeAction(a.title, vscode.CodeActionKind.QuickFix);
              action.edit = toWorkspaceEdit(a.edit);
              action.isPreferred = a.isPreferred;
              action.diagnostics = context.diagnostics.filter((d) => d.source === "umbrix");
              return action;
            });
          },
        },
        { providedCodeActionKinds: [vscode.CodeActionKind.QuickFix] }
      ),
    ];
  }
}

// ---------- Para versiones de Umbrix sin servidor ----------

/** Convierte la salida de `umbrix check` en diagnósticos del documento abierto. */
function parseErrors(document, output) {
  const lines = output.split(/\r?\n/);
  const found = [];
  lines.forEach((line, i) => {
    const error = /^(Error [^:]+):\s*(.+)$/.exec(line);
    if (!error) return;
    let message = `${error[1]}: ${error[2]}`;
    const at = /-->\s*(.*):(\d+):(\d+)(?:\s+\[U\d+\])?\s*$/.exec(lines[i + 1] || "");
    let position = new vscode.Position(0, 0);
    if (at) {
      const file = path.resolve(path.dirname(document.uri.fsPath), at[1]);
      if (path.basename(file) === path.basename(document.uri.fsPath)) {
        position = new vscode.Position(Math.max(0, at[2] - 1), Math.max(0, at[3] - 1));
      } else {
        // El error está en un módulo importado: se muestra arriba, diciendo dónde.
        message += ` (en ${at[1]}, línea ${at[2]})`;
      }
    }
    for (let j = i + 1; j < lines.length && !/^Error /.test(lines[j]); j++) {
      const hint = /^\s*ayuda: (.+)$/.exec(lines[j]);
      if (hint) message += `\n${hint[1]}`;
    }
    const range =
      document.getWordRangeAtPosition(position) ||
      new vscode.Range(position, position.translate(0, 1));
    found.push(new vscode.Diagnostic(range, message, vscode.DiagnosticSeverity.Error));
  });
  return found;
}

function runDiagnostics(document, collection) {
  if (!document || !isUmbrix(document) || document.uri.scheme !== "file") return;
  const file = document.uri.fsPath;
  execFile(program(), ["check", file], { cwd: path.dirname(file) }, (err, _stdout, stderr) => {
    collection.set(document.uri, err ? parseErrors(document, stderr || "") : []);
  });
}

function functionItem([name, signature], detail) {
  const isValue = signature.startsWith("=");
  const kind = vscode.CompletionItemKind[isValue ? "Constant" : "Function"];
  const item = new vscode.CompletionItem(name, kind);
  item.detail = `${name}${isValue ? " " : signature.startsWith("(") ? "" : ": "}${signature}`;
  item.documentation = detail;
  return item;
}

function provideCompletions(document, position) {
  const before = document.lineAt(position).text.slice(0, position.character);

  if (/\b(?:usar|use)\s+"[^"]*$/.test(before)) {
    return Object.keys(CATALOG)
      .filter((name) => name.startsWith("std/"))
      .map((name) => {
        const item = new vscode.CompletionItem(name, vscode.CompletionItemKind.Module);
        item.range = new vscode.Range(
          position.translate(0, -/[^"]*$/.exec(before)[0].length),
          position
        );
        return item;
      });
  }

  const member = /\b([a-z]\w*)\.\w*$/.exec(before);
  if (member) return (CATALOG[member[1]] || []).map((f) => functionItem(f, member[1]));

  const items = [];
  for (const [spanish, short, detail] of KEYWORDS) {
    for (const word of [spanish, short]) {
      const item = new vscode.CompletionItem(word, vscode.CompletionItemKind.Keyword);
      item.detail = `${detail} (${spanish} / ${short})`;
      // Las palabras en español aparecen primero.
      item.sortText = `${word === spanish ? "1" : "3"}${word}`;
      items.push(item);
    }
  }
  for (const [label, detail, body] of SNIPPETS) {
    const item = new vscode.CompletionItem(label, vscode.CompletionItemKind.Snippet);
    item.detail = detail;
    item.insertText = new vscode.SnippetString(body);
    item.sortText = `2${label}`;
    items.push(item);
  }
  items.push(...CATALOG[""].map((f) => functionItem(f, "Función integrada")));
  for (const name of Object.keys(CATALOG)) {
    if (name && !name.startsWith("std/")) {
      items.push(new vscode.CompletionItem(name, vscode.CompletionItemKind.Module));
    }
  }
  // Acciones de los módulos std que este archivo importa.
  for (const [, name] of document.getText().matchAll(/^\s*(?:usar|use)\s+"(std\/\w+)"/gm)) {
    items.push(...(CATALOG[name] || []).map((f) => functionItem(f, name)));
  }
  return items;
}

/** Lo que se puede hacer solo con `umbrix check`: errores al guardar y nombres conocidos. */
function registerBasics(collection) {
  vscode.workspace.textDocuments.forEach((doc) => runDiagnostics(doc, collection));
  return [
    vscode.workspace.onDidOpenTextDocument((doc) => runDiagnostics(doc, collection)),
    vscode.workspace.onDidSaveTextDocument((doc) => runDiagnostics(doc, collection)),
    vscode.workspace.onDidCloseTextDocument((doc) => collection.delete(doc.uri)),
    vscode.languages.registerCompletionItemProvider(
      LANGUAGE,
      { provideCompletionItems: provideCompletions },
      ".",
      "/",
      '"'
    ),
  ];
}

// ---------- Extensión ----------

/** Ejecuta `umbrix orden archivo` a la vista de la persona. */
function runInTerminal(command, document) {
  const file = document.uri.fsPath;
  const folder = vscode.workspace.getWorkspaceFolder(document.uri);
  // Sin pasar por una terminal que lea la orden: el nombre de un archivo puede tener $ o `.
  const execution = new vscode.ProcessExecution(program(), [command, file], {
    cwd: folder ? folder.uri.fsPath : path.dirname(file),
  });
  const name = `${command} ${path.basename(file)}`;
  const task = new vscode.Task({ type: "process" }, vscode.TaskScope.Workspace, name, "umbrix", execution);
  return vscode.tasks.executeTask(task);
}

// ---------- Depurar ----------

/** El programa abierto, cuando se depura sin un `launch.json`. */
const debugConfigurations = {
  resolveDebugConfiguration(_folder, config) {
    if (config.type || config.request || config.name) return config;
    const editor = vscode.window.activeTextEditor;
    if (!editor || editor.document.languageId !== "umbrix") return undefined;
    return debugConfiguration(editor.document);
  },
};

function debugConfiguration(document) {
  const folder = vscode.workspace.getWorkspaceFolder(document.uri);
  return {
    type: "umbrix",
    request: "launch",
    name: `Depurar ${path.basename(document.uri.fsPath)}`,
    program: document.uri.fsPath,
    cwd: folder ? folder.uri.fsPath : path.dirname(document.uri.fsPath),
  };
}

const debugAdapters = {
  async createDebugAdapterDescriptor() {
    const version = await new Promise((resolve) => {
      execFile(program(), ["--version"], (_error, stdout) => resolve(stdout || ""));
    });
    const [major, minor] = (/(\d+)\.(\d+)/.exec(version) || [0, 0, 0]).slice(1).map(Number);
    if (major < 1 || (major === 1 && minor < 5)) {
      throw new Error("Para depurar hace falta Umbrix 1.5 o posterior. Actualízalo con 'umbrix update'.");
    }
    return new vscode.DebugAdapterExecutable(program(), ["dap"]);
  },
};

let client = null;
let basics = [];

async function connect(collection) {
  client = new Client(collection);
  if (await client.start()) return true;
  client = null;
  basics = registerBasics(collection);
  return false;
}

async function disconnect() {
  basics.forEach((b) => b.dispose());
  basics = [];
  if (client) await client.stop();
  client = null;
}

async function activate(context) {
  const collection = vscode.languages.createDiagnosticCollection("umbrix");
  const onActiveFile = (action) => async () => {
    const editor = vscode.window.activeTextEditor;
    if (!editor) return;
    await editor.document.save();
    await action(editor.document);
  };
  const inTerminal = (command) => onActiveFile((document) => runInTerminal(command, document));
  const format = (document) => {
    if (client) return vscode.commands.executeCommand("editor.action.formatDocument");
    execFile(program(), ["fmt", document.uri.fsPath], (err, _stdout, stderr) => {
      if (err) vscode.window.showErrorMessage(`No se pudo formatear: ${stderr || err.message}`);
    });
  };
  const restart = async () => {
    await disconnect();
    if (!(await connect(collection))) {
      vscode.window.showWarningMessage(
        "No se encontró un Umbrix con ayuda para el editor. Instálalo o actualízalo con 'umbrix update'."
      );
    }
  };

  context.subscriptions.push(
    collection,
    vscode.commands.registerCommand("umbrix.runFile", inTerminal("run")),
    vscode.commands.registerCommand("umbrix.debugFile", onActiveFile((document) =>
      vscode.debug.startDebugging(
        vscode.workspace.getWorkspaceFolder(document.uri),
        debugConfiguration(document)
      )
    )),
    vscode.debug.registerDebugConfigurationProvider("umbrix", debugConfigurations),
    vscode.debug.registerDebugAdapterDescriptorFactory("umbrix", debugAdapters),
    vscode.commands.registerCommand("umbrix.testFile", inTerminal("test")),
    vscode.commands.registerCommand("umbrix.buildFile", inTerminal("build")),
    vscode.commands.registerCommand("umbrix.formatFile", onActiveFile(format)),
    vscode.commands.registerCommand("umbrix.restart", restart),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("umbrix.ruta")) return restart();
    })
  );
  await connect(collection);
}

function deactivate() {
  return disconnect();
}

module.exports = { activate, deactivate, provideCompletions, parseErrors };
