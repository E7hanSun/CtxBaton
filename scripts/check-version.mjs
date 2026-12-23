#!/usr/bin/env node
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const root = process.cwd();

const pkg = JSON.parse(readFileSync(resolve(root, "package.json"), "utf8"));
const tauriConf = JSON.parse(
  readFileSync(resolve(root, "src-tauri/tauri.conf.json"), "utf8")
);
const cargoToml = readFileSync(resolve(root, "src-tauri/Cargo.toml"), "utf8");

const cargoMatch = cargoToml.match(
  /\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m
);
if (!cargoMatch) {
  console.error("Failed to parse [package] version in src-tauri/Cargo.toml");
  process.exit(1);
}

const versions = {
  "package.json": pkg.version,
  "src-tauri/tauri.conf.json": tauriConf.version,
  "src-tauri/Cargo.toml": cargoMatch[1],
};

const unique = new Set(Object.values(versions));
if (unique.size !== 1) {
  console.error("Version mismatch detected across project manifests:");
  for (const [file, ver] of Object.entries(versions)) {
    console.error(`  - ${file}: ${ver}`);
  }
  console.error('Run `pnpm bump <version>` to synchronize all manifests.');
  process.exit(1);
}

const version = pkg.version;

// Optional tag validation: --tag v0.1.0 or EXPECTED_TAG=v0.1.0
const tagFlagIdx = process.argv.indexOf("--tag");
const expectedTag =
  (tagFlagIdx !== -1 ? process.argv[tagFlagIdx + 1] : null) ||
  process.env.EXPECTED_TAG ||
  "";

if (expectedTag) {
  const normalized = expectedTag.replace(/^refs\/tags\//, "");
  if (normalized !== `v${version}`) {
    console.error(
      `Git tag mismatch: tag is '${normalized}', but project manifests are at 'v${version}'.`
    );
    process.exit(1);
  }
  console.log(`Version OK: v${version} matches tag ${normalized}`);
} else {
  console.log(`Version OK: ${version} (all 3 manifests in sync)`);
}
