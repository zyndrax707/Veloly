import { execSync } from "node:child_process";
import { cpSync, mkdirSync, rmSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const siteDir = dirname(fileURLToPath(import.meta.url));
const docsDir = resolve(siteDir, "..", "docs");
const outputDir = resolve(siteDir, "docs");
const env = { ...process.env, DOCS_BASE: "/docs/" };

execSync("npm ci", { cwd: docsDir, env, stdio: "inherit" });
execSync("npm run build", { cwd: docsDir, env, stdio: "inherit" });

rmSync(outputDir, { recursive: true, force: true });
mkdirSync(outputDir, { recursive: true });
cpSync(resolve(docsDir, ".vitepress", "dist"), outputDir, { recursive: true });
console.log(`Vercel site ready: ${outputDir}`);
