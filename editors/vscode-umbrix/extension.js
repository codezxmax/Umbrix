const vscode = require("vscode");
const { execFile } = require("child_process");

const STDLIB_MEMBERS = {
  math: [
    ["sqrt(x)", "Raíz cuadrada de x"],
    ["pow(a, b)", "Eleva a a la potencia b"],
    ["abs(x)", "Valor absoluto"],
    ["floor(x)", "Redondea hacia abajo"],
    ["ceil(x)", "Redondea hacia arriba"],
    ["sin(x)", "Seno de x"],
    ["cos(x)", "Coseno de x"],
    ["min(a, b)", "Mínimo entre a y b"],
    ["max(a, b)", "Máximo entre a y b"],
    ["pi", "Constante Pi (3.14159...)"],
    ["e", "Constante de Euler (2.71828...)"],
  ],
  fs: [
    ["read(ruta)", "Lee un archivo como text"],
    ["write(ruta, contenido)", "Escribe texto en un archivo"],
    ["exists(ruta)", "Devuelve true si el archivo existe"],
    ["remove(ruta)", "Elimina un archivo"],
    ["list(dir)", "Lista archivos y carpetas con metadatos"],
    ["walk(dir)", "Recorre recursivamente un directorio"],
    ["stat(ruta)", "Devuelve metadatos (exists, is_dir, size, name)"],
    ["mkdir(dir)", "Crea directorios recursivamente"],
    ["copy(src, dst)", "Copia un archivo"],
    ["rename(src, dst)", "Renombra o mueve un archivo"],
  ],
  path: [
    ["join(a, b)", "Une dos rutas"],
    ["name(ruta)", "Nombre del archivo"],
    ["ext(ruta)", "Extensión del archivo"],
    ["parent(ruta)", "Directorio padre"],
  ],
  json: [
    ["stringify(valor)", "Convierte un valor Umbrix a JSON"],
    ["parse(texto)", "Convierte texto JSON en valor Umbrix"],
  ],
  http: [
    ["get(url)", "Realiza una petición HTTP/HTTPS GET"],
    ["post(url, body)", "Realiza una petición HTTP/HTTPS POST"],
    ["serve(puerto, handler)", "Inicia un servidor web local"],
  ],
  web: [
    ["serve(puerto, rutas)", "Inicia servidor web con router y JSON/HTML"],
    ["html(contenido)", "Respuesta HTTP 200 text/html"],
    ["json(valor)", "Respuesta HTTP 200 application/json"],
    ["text(contenido)", "Respuesta HTTP 200 text/plain"],
    ["status(codigo, msg)", "Respuesta con código HTTP personalizado"],
    ["file(ruta)", "Sirve un archivo con detección MIME automática"],
  ],
  time: [
    ["now()", "Timestamp actual en milisegundos"],
    ["sleep(ms)", "Pausa el hilo actual por ms milisegundos"],
  ],
};

const KEYWORDS = [
  "def", "var", "act", "give", "say", "when", "else", "match",
  "shape", "loop", "in", "while", "stop", "skip", "use", "spawn",
  "bridge", "or", "true", "false",
];

const BUILTINS = [
  "map", "filter", "sum", "len", "text", "int", "float",
  "type_of", "push", "pop", "upper", "lower", "reverse", "trim",
  "split", "join", "replace", "contains", "starts_with", "ends_with", "input",
  "math", "fs", "path", "json", "http", "web", "time",
];

let umbrixTerminal = null;

function getTerminal() {
  if (!umbrixTerminal || umbrixTerminal.exitStatus !== undefined) {
    umbrixTerminal = vscode.window.createTerminal("Umbrix");
  }
  return umbrixTerminal;
}

function runDiagnostics(document, collection) {
  if (!document || document.languageId !== "umbrix" || document.uri.scheme !== "file") {
    return;
  }
  const filePath = document.uri.fsPath;
  execFile("umbrix", ["check", filePath], (err, _stdout, stderr) => {
    if (!err) {
      collection.set(document.uri, []);
      return;
    }
    const diagnostics = [];
    const lines = (stderr || "").split(/\r?\n/);
    for (let i = 0; i < lines.length; i++) {
      const msgMatch = lines[i].match(/^(Error [^:]+):\s*(.+)$/);
      if (msgMatch) {
        let lineNum = 0;
        let colNum = 0;
        if (i + 1 < lines.length) {
          const locMatch = lines[i + 1].match(/-->.*:(\d+):(\d+)/);
          if (locMatch) {
            lineNum = Math.max(0, parseInt(locMatch[1], 10) - 1);
            colNum = Math.max(0, parseInt(locMatch[2], 10) - 1);
          }
        }
        const range = new vscode.Range(lineNum, colNum, lineNum, colNum + 10);
        diagnostics.push(
          new vscode.Diagnostic(
            range,
            `${msgMatch[1]}: ${msgMatch[2]}`,
            vscode.DiagnosticSeverity.Error
          )
        );
      }
    }
    collection.set(document.uri, diagnostics);
  });
}

function activate(context) {
  const diagnostics = vscode.languages.createDiagnosticCollection("umbrix");
  context.subscriptions.push(diagnostics);

  if (vscode.window.activeTextEditor) {
    runDiagnostics(vscode.window.activeTextEditor.document, diagnostics);
  }

  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((doc) => runDiagnostics(doc, diagnostics)),
    vscode.workspace.onDidSaveTextDocument((doc) => runDiagnostics(doc, diagnostics)),
    vscode.workspace.onDidCloseTextDocument((doc) => diagnostics.delete(doc.uri))
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("umbrix.runFile", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      await editor.document.save();
      const term = getTerminal();
      term.show(true);
      term.sendText(`umbrix run "${editor.document.uri.fsPath}"`);
    }),
    vscode.commands.registerCommand("umbrix.buildFile", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      await editor.document.save();
      const term = getTerminal();
      term.show(true);
      term.sendText(`umbrix build "${editor.document.uri.fsPath}"`);
    }),
    vscode.commands.registerCommand("umbrix.formatFile", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      await editor.document.save();
      execFile("umbrix", ["fmt", editor.document.uri.fsPath], (err) => {
        if (err) {
          vscode.window.showErrorMessage(`Error formateando Umbrix: ${err.message}`);
        }
      });
    })
  );

  const completionProvider = vscode.languages.registerCompletionItemProvider(
    "umbrix",
    {
      provideCompletionItems(document, position) {
        const linePrefix = document.lineAt(position).text.slice(0, position.character);
        const dotMatch = linePrefix.match(/\b(math|fs|path|json|http|web|time)\.$/);
        if (dotMatch) {
          const mod = dotMatch[1];
          return STDLIB_MEMBERS[mod].map(([label, detail]) => {
            const item = new vscode.CompletionItem(
              label,
              label.includes("(")
                ? vscode.CompletionItemKind.Function
                : vscode.CompletionItemKind.Constant
            );
            item.insertText = label.split("(")[0];
            item.detail = detail;
            return item;
          });
        }

        const items = [];
        for (const kw of KEYWORDS) {
          items.push(new vscode.CompletionItem(kw, vscode.CompletionItemKind.Keyword));
        }
        for (const bi of BUILTINS) {
          items.push(new vscode.CompletionItem(bi, vscode.CompletionItemKind.Function));
        }
        return items;
      },
    },
    "."
  );
  context.subscriptions.push(completionProvider);
}

function deactivate() {}

module.exports = { activate, deactivate };
