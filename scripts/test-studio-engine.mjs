#!/usr/bin/env node
// Integration test for @solo-website-system/studio-engine (#70, #71).
// Builds native `solo` and `sws-wasm` (--target nodejs) unless SWS_WASM_PKG /
// SOLO_BIN are provided, then exercises both direct `StudioEngine` and the
// `MessagePort` Worker adapter (`attachSessionHost` + `createPortEngine`).

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { StudioEngine } from '../packages/@solo-website-system/studio-engine/src/index.mjs';
import {
  attachSessionHost,
  createPortEngine,
} from '../packages/@solo-website-system/studio-engine/src/worker-adapter.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..');
const targetDir = process.env.CARGO_TARGET_DIR || path.join(repoRoot, 'target');

function ensureWasmAndCli() {
  let soloBin = process.env.SOLO_BIN;
  if (!soloBin) {
    execFileSync('cargo', ['build', '-p', 'sws-cli', '--features', 'pack-hospitality', '--locked'], {
      cwd: repoRoot,
      stdio: 'inherit',
    });
    soloBin = path.join(targetDir, 'debug/solo');
  }

  let pkgDir = process.env.SWS_WASM_PKG;
  if (!pkgDir) {
    execFileSync('cargo', ['build', '-p', 'sws-wasm', '--target', 'wasm32-unknown-unknown', '--locked'], {
      cwd: repoRoot,
      stdio: 'inherit',
    });
    pkgDir = path.join(targetDir, 'studio-engine-wasm');
    fs.rmSync(pkgDir, { recursive: true, force: true });
    execFileSync(
      'wasm-bindgen',
      ['--out-dir', pkgDir, '--target', 'nodejs', path.join(targetDir, 'wasm32-unknown-unknown/debug/sws_wasm.wasm')],
      { cwd: repoRoot, stdio: 'inherit' },
    );
    fs.renameSync(path.join(pkgDir, 'sws_wasm.js'), path.join(pkgDir, 'sws_wasm.cjs'));
  }

  const wasm = createRequire(import.meta.url)(path.join(pkgDir, 'sws_wasm.cjs'));
  return { soloBin, wasm };
}

function findFirstTextUidInSection(outlineNodes, sectionTag = 'section') {
  for (const node of outlineNodes ?? []) {
    if (node.tag === sectionTag) {
      const stack = [...(node.children ?? [])];
      while (stack.length > 0) {
        const cur = stack.shift();
        if (cur.kind === 'text' && cur.uid) {
          return { sectionUid: node.uid, textUid: cur.uid };
        }
        if (cur.children) stack.unshift(...cur.children);
      }
    }
    if (node.children) {
      const hit = findFirstTextUidInSection(node.children, sectionTag);
      if (hit) return hit;
    }
  }
  return null;
}

const { soloBin, wasm } = ensureWasmAndCli();
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'solo-studio-engine-'));
const venue = path.join(repoRoot, 'packs/hospitality/demo/venue.json');

try {
  // 1. Eject the fictional hospitality demo to legacy IR.
  const legacyPath = path.join(work, 'legacy.json');
  execFileSync(soloBin, ['edit', 'eject', venue, '--out', legacyPath], {
    cwd: repoRoot,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const legacyIr = fs.readFileSync(legacyPath, 'utf8');

  // Bad inputs rejected before creating a session.
  assert.throws(() => StudioEngine.open(wasm, '{not json'), /InvalidJson|invalid IR JSON/i);
  assert.throws(() => StudioEngine.open(wasm, legacyIr), /not_upgraded/);

  // 2. Open with autoUpgrade -> single parse into Rust memory, no JS IR mirror.
  const engine = StudioEngine.open(wasm, legacyIr, { autoUpgrade: true });
  assert.ok(engine.upgradeReport.assigned.length > 500, 'upgraded demo stable IDs');
  assert.equal(Object.keys(engine).length, 0, 'StudioEngine must not expose/mirror canonical IR on JS fields');

  const initialIr = engine.exportIr();
  const snap = engine.renderPreviewPage('index');
  assert.ok(snap.body_html.includes('data-sws-section='), 'preview snapshot carries keyed section attrs');
  assert.ok(snap.token_css.includes(':root'), 'preview snapshot includes token CSS');

  // 3. Batch coalescing via queueCommand (3 commands in one tick -> 1 undo step).
  const outline = engine.getOutline('index');
  const target = findFirstTextUidInSection(outline.nodes, 'section');
  assert.ok(target, 'demo index page has a text node inside a section');

  const sel = engine.select(target.sectionUid);
  assert.equal(sel.selected_uid, target.sectionUid);
  assert.equal(sel.node.tag, 'section');

  const p1 = engine.queueCommand({ op: 'set_color_token', key: 'accent', hex: '#123456' }, { label: 'Coalesced batch' });
  const p2 = engine.queueCommand({ op: 'set_color_token', key: 'bg', hex: '#FAF8F5' });
  const p3 = engine.queueCommand({ op: 'set_text', uid: target.textUid, value: 'Hearthside Menu' });
  const [r1, r2, r3] = await Promise.all([p1, p2, p3]);
  assert.equal(r1.revision, r2.revision);
  assert.equal(r2.revision, r3.revision);
  assert.equal(r1.history.undo_depth, 1, '3 queued commands coalesced into 1 undo step');
  assert.equal(r1.preview_delta.kind, 'sections');
  assert.equal(r1.preview_delta.recompiled_section_count, 1, 'only the single dirty section was recompiled');
  assert.equal(r1.preview_delta.updated_sections[0].uid, target.sectionUid);
  assert.ok(r1.preview_delta.updated_sections[0].html.includes('Hearthside Menu'));

  // Undo restores exact base IR.
  const undoneCoalesced = engine.undo();
  assert.equal(undoneCoalesced.changed, true);
  assert.equal(engine.exportIr(), initialIr);

  // 4. Sustained ephemeral token scrub: 10 rapid updates -> 0 undo steps, 0 HTML recompiles.
  const scrubPromises = [];
  for (let i = 0; i < 9; i += 1) {
    scrubPromises.push(engine.scrubTokens({ colors: { accent: `#0${i}0${i}0${i}` } }));
  }
  scrubPromises.push(engine.scrubTokens({ colors: { text: '#777777', bg: '#888888' } }));
  const scrubResults = await Promise.all(scrubPromises);
  const lastScrub = scrubResults[scrubResults.length - 1];
  assert.equal(lastScrub.undo_depth, 0, 'ephemeral scrub allocates 0 undo entries');
  assert.equal(lastScrub.revision, 2, 'ephemeral scrub does not bump revision');
  assert.ok(lastScrub.token_css.includes('--text: #777777;'));
  assert.ok(
    lastScrub.diagnostics.some((d) => d.code === 'contrast_ratio_too_low'),
    'Rust contrast diagnostic fires live during ephemeral scrub',
  );
  assert.equal(engine.exportIr(), initialIr, 'ephemeral scrub does not mutate committed IR');

  // Cancel scrub restores committed tokens.
  const cancelled = engine.cancelTokenScrub();
  assert.ok(cancelled.token_css.includes('--text: #241207;'));
  assert.equal(cancelled.diagnostics.length, 0);

  // Scrub to valid AA palette and commit -> 1 undo step & TokensOnly delta.
  await engine.scrubTokens({ colors: { accent: '#6B1F2A' } });
  const committedScrub = await engine.commitTokenScrub({ label: 'Adjust accent' });
  assert.equal(committedScrub.changed, true);
  assert.equal(committedScrub.history.undo_depth, 1);
  assert.equal(committedScrub.preview_delta.kind, 'tokens_only');
  assert.equal(committedScrub.preview_delta.recompiled_section_count, 0);

  // 5. Native CLI vs Wasm production output parity + zero preview leakage.
  const savedPath = path.join(work, 'saved.json');
  fs.writeFileSync(savedPath, engine.exportIr());
  const nativeOutDir = path.join(work, 'native-out');
  execFileSync(soloBin, ['build', savedPath, nativeOutDir], {
    cwd: repoRoot,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const wasmProd = engine.compileProduction();
  for (const [rel, content] of Object.entries(wasmProd.files)) {
    const diskBytes = fs.readFileSync(path.join(nativeOutDir, rel));
    assert.ok(
      diskBytes.equals(Buffer.from(content, 'utf8')),
      `production output differs between native CLI and StudioEngine for ${rel}`,
    );
    if (rel.endsWith('.html')) {
      assert.ok(!content.includes('data-sws-'), `preview hook leaked into ${rel}`);
      assert.ok(!content.includes(target.sectionUid), `uid leaked into ${rel}`);
    }
  }

  const seoProj = engine.getSeo();
  assert.ok(seoProj.pages.length >= 4, 'seo projection includes demo pages');
  assert.ok(
    seoProj.seo.redirects.some((r) => r.from === '/menu' && r.to === '/#menu' && r.status === 301),
    'demo seo projection includes /menu -> /#menu redirect',
  );

  const formsProj = engine.getForms();
  assert.equal(formsProj.max_fields, 32);
  assert.equal(formsProj.max_body_bytes, 16384);
  engine.dispatchBatch({
    version: 1,
    commands: [
      {
        op: 'upsert_form_schema',
        form: {
          id: 'catering',
          action: '/api/forms/catering',
          method: 'POST',
          turnstile_action: 'catering',
          fields: [
            { name: 'email', label: 'Email', kind: 'email', required: true },
            { name: 'source_route', label: '', kind: 'route', required: false },
          ],
        },
      },
    ],
  });
  assert.equal(engine.getForms().forms.catering.action, '/api/forms/catering');
  engine.undo();
  assert.equal(engine.getForms().forms.catering, undefined);

  engine.close();
  assert.equal(engine.isClosed, true);
  assert.throws(() => engine.getStateSummary(), /session_closed/);

  // 6. MessagePort / Worker adapter parity test.
  const channel = new MessageChannel();
  const detachHost = attachSessionHost(channel.port1, wasm);
  const portClient = createPortEngine(channel.port2);

  const opened = await portClient.open(legacyIr, { autoUpgrade: true });
  assert.equal(opened.summary.active_page_id, 'index');
  const portSnap = await portClient.renderPreviewPage('index');
  assert.equal(portSnap.page_id, snap.page_id);

  const portBatch = await portClient.dispatchBatch({
    version: 1,
    commands: [{ op: 'set_text', uid: target.textUid, value: 'Port Menu' }],
  });
  assert.equal(portBatch.preview_delta.kind, 'sections');
  assert.equal(portBatch.preview_delta.recompiled_section_count, 1);

  const portSeo = await portClient.getSeo();
  assert.equal(portSeo.pages.length, seoProj.pages.length);

  const portForms = await portClient.getForms();
  assert.equal(portForms.max_body_bytes, 16384);

  await assert.rejects(
    () => portClient.dispatchBatch({ version: 1, commands: [] }),
    /empty_batch/,
  );

  await portClient.close();
  detachHost();
  await assert.rejects(() => portClient.getStateSummary(), /port_closed/);

  // 7. Static import wrapper check (#83-#87).
  const importedFolder = StudioEngine.importStaticFiles(wasm, {
    sourceName: 'harbor-bakehouse',
    files: [
      {
        path: 'index.html',
        bytes: Buffer.from(
          '<!doctype html><html lang="en"><head><title>Harbor Bakehouse</title></head><body><main><h1>Sourdough Loaves</h1><p>Baked on Pier Road.</p></main></body></html>',
          'utf8',
        ),
      },
    ],
  });
  assert.equal(importedFolder.ok, true);
  assert.ok(importedFolder.ir_json.includes('Sourdough Loaves'));
  assert.throws(() => StudioEngine.importStaticZip(wasm, 'empty.zip', 'not-bytes'), TypeError);
  const badZip = StudioEngine.importStaticZip(wasm, 'empty.zip', new TextEncoder().encode('bad'));
  assert.equal(badZip.ok, false);

  console.log('test-studio-engine: ALL assertions passed (direct + MessagePort parity)');
} finally {
  fs.rmSync(work, { recursive: true, force: true });
}
