#!/usr/bin/env node
// Audit permissive open-source licenses across @solo-website-system/* workspace
// packages, apps/builder, and their bundled/runtime npm dependencies (#81).
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

export const ALLOWED_LICENSES = new Set([
  'MIT',
  'Apache-2.0',
  'MIT OR Apache-2.0',
  'BSD-2-Clause',
  'BSD-3-Clause',
  'ISC',
  '0BSD',
  'CC0-1.0',
  'OFL-1.1',
  'Unicode-DFS-2016',
]);

const RUNTIME_DEPS = ['idiomorph', 'preact', '@preact/signals', '@preact/signals-core'];

export function checkLicenses(root = repoRoot) {
  const problems = [];
  const checked = [];

  const packagesDir = path.join(root, 'packages/@solo-website-system');
  const workspaceDirs = fs
    .readdirSync(packagesDir, { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => path.join(packagesDir, d.name));
  workspaceDirs.push(path.join(root, 'apps/builder'));

  for (const dir of workspaceDirs) {
    const pkgPath = path.join(dir, 'package.json');
    if (!fs.existsSync(pkgPath)) {
      problems.push(`missing package.json in ${path.relative(root, dir)}`);
      continue;
    }
    const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
    if (pkg.license !== 'MIT OR Apache-2.0') {
      problems.push(
        `${path.relative(root, pkgPath)}: license must be "MIT OR Apache-2.0", found ${JSON.stringify(pkg.license)}`,
      );
    }
    for (const licFile of ['LICENSE-MIT', 'LICENSE-APACHE']) {
      if (!fs.existsSync(path.join(dir, licFile))) {
        problems.push(`${path.relative(root, dir)}: missing ${licFile}`);
      }
    }
    checked.push(`${pkg.name}@${pkg.version} (${pkg.license})`);
  }

  for (const dep of RUNTIME_DEPS) {
    const depPkgPath = path.join(root, 'node_modules', dep, 'package.json');
    if (!fs.existsSync(depPkgPath)) {
      problems.push(`missing runtime dependency ${dep} in node_modules (run npm ci)`);
      continue;
    }
    const depPkg = JSON.parse(fs.readFileSync(depPkgPath, 'utf8'));
    if (!ALLOWED_LICENSES.has(depPkg.license)) {
      problems.push(
        `dependency ${dep}@${depPkg.version} has disallowed license ${JSON.stringify(depPkg.license)}`,
      );
    }
    checked.push(`${depPkg.name}@${depPkg.version} (${depPkg.license})`);
  }

  const fontManifestPath = path.join(root, 'core/fonts/manifest.json');
  if (fs.existsSync(fontManifestPath)) {
    const manifest = JSON.parse(fs.readFileSync(fontManifestPath, 'utf8'));
    for (const font of manifest.fonts || []) {
      if (font.license === 'System') {
        checked.push(`font:${font.id} (System)`);
        continue;
      }
      if (!ALLOWED_LICENSES.has(font.license)) {
        problems.push(`bundled font ${font.id} has disallowed license ${JSON.stringify(font.license)}`);
      }
      if (!font.license_file || !fs.existsSync(path.join(root, 'core/fonts', font.license_file))) {
        problems.push(`bundled font ${font.id} missing license_file ${JSON.stringify(font.license_file)}`);
      }
      for (const face of font.faces || []) {
        const facePath = path.join(root, 'core/fonts', face.file);
        if (!fs.existsSync(facePath)) {
          problems.push(`bundled font face missing: core/fonts/${face.file}`);
          continue;
        }
        const bytes = fs.readFileSync(facePath);
        const sha = crypto.createHash('sha256').update(bytes).digest('hex');
        if (bytes.byteLength !== face.bytes) {
          problems.push(`bundled font ${face.file} size ${bytes.byteLength} != manifest ${face.bytes}`);
        }
        if (sha !== face.sha256) {
          problems.push(`bundled font ${face.file} sha256 ${sha} != manifest ${face.sha256}`);
        }
      }
      checked.push(`font:${font.id} (${font.license})`);
    }
  }

  return { ok: problems.length === 0, checked, problems };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const res = checkLicenses(repoRoot);
  if (!res.ok) {
    for (const p of res.problems) console.error(`LICENSE ERROR: ${p}`);
    process.exit(1);
  }
  console.log(`check:licenses OK (${res.checked.length} packages/runtime deps verified permissive)`);
}
