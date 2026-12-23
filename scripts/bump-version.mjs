#!/usr/bin/env node
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const next = (process.argv[2] || "").replace(/^v/, "").trim();
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(next)) {
  console.error("Usage: pnpm bump <semver>  (e.g. pnpm bump 0.2.0)");
  process.exit(1);
}

const root = process.cwd();

// 1. package.json
const pkgPath = resolve(root, "package.json");
const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
const prev = pkg.version;
pkg.version = next;
writeFileSync(pkgPath, `${JSON.stringify(pkg, null, 2)}\n`);

// 2. src-tauri/tauri.conf.json
const tauriPath = resolve(root, "src-tauri/tauri.conf.json");
const tauriConf = JSON.parse(readFileSync(tauriPath, "utf8"));
tauriConf.version = next;
writeFileSync(tauriPath, `${JSON.stringify(tauriConf, null, 2)}\n`);

// 3. src-tauri/Cargo.toml ([package] version only)
const cargoPath = resolve(root, "src-tauri/Cargo.toml");
const cargoRaw = readFileSync(cargoPath, "utf8");
const cargoNext = cargoRaw.replace(
  /(\[package\][\s\S]*?^version\s*=\s*")[^"]+(")/m,
  `$1${next}$2`
);
if (cargoNext === cargoRaw && prev !== next) {
  console.error("Failed to update version in src-tauri/Cargo.toml");
  process.exit(1);
}
writeFileSync(cargoPath, cargoNext);

console.log(`Bumped CtxBaton version: ${prev} -> ${next}`);
console.log("Updated:");
console.log("  - package.json");
console.log("  - src-tauri/tauri.conf.json");
console.log("  - src-tauri/Cargo.toml");
console.log("");
console.log("Next steps:");
console.log(`  git add package.json src-tauri/tauri.conf.json src-tauri/Cargo.toml`);
console.log(`  git commit -m "chore(release): bump version to v${next}"`);
console.log(`  git tag -a v${next} -m "CtxBaton v${next}"`);
console.log(`  git push origin main v${next}`);
