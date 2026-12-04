#!/usr/bin/env node
// Deterministic drift check across all 10 built-in starter templates (#97).
// Usage:
//   node scripts/check-starters.mjs           # check against core/starters/checksums.json
//   node scripts/check-starters.mjs --update  # regenerate core/starters/checksums.json
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');
const checksumsPath = path.join(repoRoot, 'core/starters/checksums.json');
const updateMode = process.argv.includes('--update');

function walkFiles(dir, prefix = '') {
  const out = {};
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      Object.assign(out, walkFiles(full, rel));
    } else if (entry.isFile()) {
      const bytes = fs.readFileSync(full);
      out[rel] = {
        bytes: bytes.byteLength,
        sha256: crypto.createHash('sha256').update(bytes).digest('hex'),
      };
    }
  }
  return out;
}

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-starters-drift-'));
try {
  execFileSync('cargo', ['build', '-p', 'sws-cli', '--features', 'pack-hospitality', '--locked'], {
    cwd: repoRoot,
    stdio: 'inherit',
  });
  const soloBin = path.join(repoRoot, 'target/debug/solo');
  const listRaw = execFileSync(soloBin, ['init', '--list-templates'], {
    cwd: repoRoot,
    encoding: 'utf8',
  });
  const starters = listRaw
    .trim()
    .split('\n')
    .filter(Boolean)
    .map((line) => {
      const [id, category, mode, name] = line.split('\t');
      return { id, category, mode, name };
    });

  assert.ok(starters.length >= 8 && starters.length <= 12, `Expected 8-12 starters, got ${starters.length}`);

  const actual = {
    schema_version: 1,
    count: starters.length,
    starters: {},
  };

  for (const meta of starters) {
    const projDir = path.join(tmpDir, meta.id, 'src');
    const outDir = path.join(tmpDir, meta.id, 'public');
    execFileSync(soloBin, ['init', projDir, '--template', meta.id], {
      cwd: repoRoot,
      stdio: 'pipe',
    });
    const irPath = path.join(projDir, 'site.ir.json');
    const irText = fs.readFileSync(irPath, 'utf8');
    execFileSync(soloBin, ['check', irPath], { cwd: repoRoot, stdio: 'pipe' });
    execFileSync(soloBin, ['build', irPath, outDir], { cwd: repoRoot, stdio: 'pipe' });
    actual.starters[meta.id] = {
      name: meta.name,
      category: meta.category,
      mode: meta.mode,
      ir_sha256: crypto.createHash('sha256').update(irText).digest('hex'),
      files: walkFiles(outDir),
    };
  }

  if (updateMode) {
    fs.mkdirSync(path.dirname(checksumsPath), { recursive: true });
    fs.writeFileSync(checksumsPath, `${JSON.stringify(actual, null, 2)}\n`);
    console.log(`starters: updated ${path.relative(repoRoot, checksumsPath)} (${starters.length} templates)`);
  } else {
    assert.ok(fs.existsSync(checksumsPath), `Missing starter checksums: ${checksumsPath}`);
    const expected = JSON.parse(fs.readFileSync(checksumsPath, 'utf8'));
    assert.deepEqual(
      actual,
      expected,
      'Starter templates drifted from core/starters/checksums.json — run `npm run starters:update` if intentional.',
    );
    console.log(`starters:check OK (${starters.length} starter fixtures verified byte-stable)`);
  }
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
