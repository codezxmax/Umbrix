const vscode = require("vscode");
const path = require("path");
const { execFile } = require("child_process");

// Nombres y firmas de las funciones nativas ("", "math", "fs"...) y de cada módulo std.
// Se genera desde el código de Umbrix: ver CONTRIBUTING.md.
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
  ["mientras", "while", "Repite mientras se cumpla"],
  ["parar", "stop", "Termina el bucle"],
  ["seguir", "skip", "Pasa a la siguiente vuelta"],
  ["si_falla", "or", "Valor de rescate si hay un error"],
  ["estructura", "shape", "Declara una estructura"],
  ["opciones", "enum", "Declara un conjunto de opciones"],
  ["usar", "use", "Importa un módulo"],
  ["paralelo", "spawn", "Ejecuta en segundo plano"],
  ["puente", "bridge", "Ejecuta código de otro lenguaje"],
  ["verdadero", "true", "Valor lógico"],
  ["falso", "false", "Valor lógico"],
];

const SNIPPETS = [
  ["accion", "Acción con bloque", "accion ${1:nombre}(${2:x: int}) -> ${3:int} {\n\t$0\n}"],
  ["accion corta", "Acción de una línea", "accion ${1:nombre}(${2:x: int}) => $0"],
  ["si", "Condición", "si ${1:condicion} {\n\t$0\n}"],
  ["si sino", "Condición con alternativa", "si ${1:condicion} {\n\t$2\n} sino {\n\t$0\n}"],
  ["bucle en", "Recorrer una lista", "bucle ${1:item} en ${2:lista} {\n\t$0\n}"],
  ["bucle clave valor", "Recorrer un mapa", "bucle ${1:clave}, ${2:valor} en ${3:mapa} {\n\t$0\n}"],
  ["bucle mientras", "Repetir mientras se cumpla", "bucle mientras ${1:condicion} {\n\t$0\n}"],
  ["segun", "Elegir entre casos", "segun ${1:valor} {\n\t${2:caso} => $3\n\t_ => $0\n}"],
  ["estructura", "Estructura con campos", "estructura ${1:Nombre} {\n\t${2:campo}: ${3:text},$0\n}"],
  ["opciones", "Conjunto de opciones", "opciones ${1:Estado} { ${2:Activo}, ${3:Inactivo} }$0"],
];

let terminal = null;

function getTerminal() {
  if (!terminal || terminal.exitStatus !== undefined) {
    terminal = vscode.window.createTerminal("Umbrix");
  }
  return terminal;
}

/** Convierte la salida de `umbrix check` en diagnósticos del documento abierto. */
function parseErrors(document, output) {
  const lines = output.split(/\r?\n/);
  const found = [];
  lines.forEach((line, i) => {
    const error = /^(Error [^:]+):\s*(.+)$/.exec(line);
    if (!error) return;
    let message = `${error[1]}: ${error[2]}`;
    const at = /-->\s*(.*):(\d+):(\d+)\s*$/.exec(lines[i + 1] || "");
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
  if (!document || document.languageId !== "umbrix" || document.uri.scheme !== "file") return;
  const file = document.uri.fsPath;
  execFile("umbrix", ["check", file], { cwd: path.dirname(file) }, (err, _stdout, stderr) => {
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

function activate(context) {
  const diagnostics = vscode.languages.createDiagnosticCollection("umbrix");
  vscode.workspace.textDocuments.forEach((doc) => runDiagnostics(doc, diagnostics));

  const onActiveFile = (action) => async () => {
    const editor = vscode.window.activeTextEditor;
    if (!editor) return;
    await editor.document.save();
    action(editor.document.uri.fsPath);
  };
  const inTerminal = (command) =>
    onActiveFile((file) => {
      getTerminal().show(true);
      getTerminal().sendText(`umbrix ${command} "${file}"`);
    });

  context.subscriptions.push(
    diagnostics,
    vscode.workspace.onDidOpenTextDocument((doc) => runDiagnostics(doc, diagnostics)),
    vscode.workspace.onDidSaveTextDocument((doc) => runDiagnostics(doc, diagnostics)),
    vscode.workspace.onDidCloseTextDocument((doc) => diagnostics.delete(doc.uri)),
    vscode.commands.registerCommand("umbrix.runFile", inTerminal("run")),
    vscode.commands.registerCommand("umbrix.testFile", inTerminal("test")),
    vscode.commands.registerCommand("umbrix.buildFile", inTerminal("build")),
    vscode.commands.registerCommand(
      "umbrix.formatFile",
      onActiveFile((file) =>
        execFile("umbrix", ["fmt", file], (err, _stdout, stderr) => {
          if (err) vscode.window.showErrorMessage(`No se pudo formatear: ${stderr || err.message}`);
        })
      )
    ),
    vscode.languages.registerCompletionItemProvider(
      "umbrix",
      { provideCompletionItems: provideCompletions },
      ".",
      "/",
      '"'
    )
  );
}

function deactivate() {}

module.exports = { activate, deactivate, provideCompletions, parseErrors };
