// Demo real: ejecutar código Umbrix (.urx) desde Node.js / TypeScript
import { execFileSync } from "node:child_process";
import path from "node:path";

const urxFile = path.resolve(import.meta.dirname, "..", "examples", "pipelines.urx");
const output = execFileSync("umbrix", ["run", urxFile], { encoding: "utf-8" });

console.log("Ejecutado desde Node.js =>");
console.log(output.trim());
