// Guards that the tag release workflow runs the same Rust gates and Studio
// release build as CI, so a release tag is never verified by a weaker subset.
// Text-level on purpose: the repository has no YAML parser dependency.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const ci = read('.github/workflows/ci.yml');
const release = read('.github/workflows/release.yml');

// Body of one top-level job (from `  <name>:` up to the next two-space key).
function job(workflow, name) {
  const lines = workflow.split('\n');
  const start = lines.indexOf(`  ${name}:`);
  assert.notEqual(start, -1, `job ${name} not found`);
  const end = lines.findIndex((line, i) => i > start && /^ {2}\S/.test(line));
  return lines.slice(start, end === -1 ? undefined : end).join('\n');
}

// Shell commands starting with `prefix`, whitespace-normalized, in order.
function commands(text, prefix) {
  return text
    .split('\n')
    .map((line) => line.trim().replace(/^run:\s*/, '').replace(/\s+/g, ' '))
    .filter((line) => line.startsWith(prefix));
}

const ciRust = job(ci, 'rust');
const ciWeb = job(ci, 'web');
const verify = job(release, 'verify');

test('release verify runs the same cargo test commands as ci rust', () => {
  const expected = commands(ciRust, 'cargo test');
  assert.ok(expected.length >= 2);
  assert.deepEqual(commands(verify, 'cargo test'), expected);
});

test('release verify runs the same wasm clippy commands (same package list) as ci rust', () => {
  const expected = commands(ciRust, 'cargo clippy');
  assert.ok(expected.length >= 2);
  assert.deepEqual(commands(verify, 'cargo clippy'), expected);
});

test('release verify runs cargo deny like ci rust', () => {
  for (const body of [ciRust, verify]) {
    assert.match(body, /uses: EmbarkStudios\/cargo-deny-action@v2\n\s+with:\n\s+command: check/);
  }
});

test('release verify builds the Studio Worker and checks it for the dev-auth hook like ci web', () => {
  for (const cmd of ['npm run studio:build', 'npm run check:studio:release -- --require-artifact']) {
    assert.ok(commands(ciWeb, cmd).length === 1, `ci web should run ${cmd}`);
    assert.ok(commands(verify, cmd).length === 1, `release verify must run ${cmd}`);
  }
  const install = commands(ciWeb, 'cargo install worker-build');
  assert.deepEqual(commands(verify, 'cargo install worker-build'), install);
});

test('release verify has no conditional package probing', () => {
  assert.doesNotMatch(verify, /core\/Cargo\.toml/);
  assert.doesNotMatch(verify, /FLAGS/);
});

test('pre-release tags publish a pre-release and skip the static site deploys', () => {
  const publish = job(release, 'release-publish');
  assert.match(publish, /--prerelease/);
  assert.match(publish, /steps\.channel\.outputs\.prerelease \}\}" = "true" \]; then\n\s+echo "Skipping Cloudflare/);
  for (const step of ['Deploy landing site', 'Deploy docs site']) {
    const at = publish.indexOf(step);
    assert.notEqual(at, -1, `${step} step not found`);
    assert.match(publish.slice(at), /^[^\n]*\n\s+if: steps\.cf_deploy\.outputs\.enabled == 'true'/);
  }
  assert.match(job(release, 'release-pack-hospitality'), /--prerelease/);
});

test('deploy-demo runs after release-publish only on stable v* tags and keeps contents:read', () => {
  const publishIdx = release.indexOf('\n  release-publish:');
  const deployIdx = release.indexOf('\n  deploy-demo:');
  const packIdx = release.indexOf('\n  release-pack-hospitality:');
  assert.notEqual(publishIdx, -1);
  assert.notEqual(deployIdx, -1);
  assert.notEqual(packIdx, -1);
  assert.ok(deployIdx > publishIdx, 'deploy-demo must appear after release-publish');
  assert.ok(deployIdx < packIdx, 'deploy-demo must appear before release-pack-hospitality');

  const deployDemo = job(release, 'deploy-demo');
  assert.match(deployDemo, /^\s+needs:\s*release-publish$/m);
  assert.match(
    deployDemo,
    /^\s+if:\s*startsWith\(github\.ref,\s*'refs\/tags\/v'\)\s*&&\s*!contains\(github\.ref_name,\s*'-'\)$/m,
  );
  assert.doesNotMatch(deployDemo, /^\s+permissions:/m);
});

test('deploy-demo skips gracefully when required demo secret or vars are unset', () => {
  const deployDemo = job(release, 'deploy-demo');
  const stepsSection = deployDemo.split(/\n\s+steps:\n/)[1];
  assert.ok(stepsSection, 'deploy-demo must define steps');
  const steps = stepsSection.split(/\n {6}- /);
  assert.ok(steps.length >= 2, 'deploy-demo must define config check + gated deploy steps');

  const configStep = steps[0];
  assert.match(configStep, /id:\s*demo_config/);
  for (const ref of [
    'secrets.CLOUDFLARE_API_TOKEN',
    'vars.SWS_DEMO_D1_DATABASE_ID',
    'vars.SWS_DEMO_TURNSTILE_SITE_KEY',
  ]) {
    assert.ok(configStep.includes(ref), `demo_config step must read ${ref}`);
  }
  assert.match(
    configStep,
    /\[ -z "\$CLOUDFLARE_API_TOKEN" \] \|\| \[ -z "\$SWS_DEMO_D1_DATABASE_ID" \] \|\| \[ -z "\$SWS_DEMO_TURNSTILE_SITE_KEY" \]/,
  );
  assert.match(configStep, /enabled=false/);
  assert.match(configStep, /exit 0/);
  assert.match(configStep, /enabled=true/);

  for (let i = 1; i < steps.length; i += 1) {
    assert.match(
      steps[i],
      /^\s+if:.*steps\.demo_config\.outputs\.enabled == 'true'/m,
      `deploy-demo step #${i + 1} must be gated on steps.demo_config.outputs.enabled == 'true'`,
    );
  }
});

test('deploy-demo uses pinned repo toolchain/actions and runs render:check + build', () => {
  const deployDemo = job(release, 'deploy-demo');
  assert.match(deployDemo, /uses: actions\/checkout@v4/);
  assert.match(
    deployDemo,
    /uses: dtolnay\/rust-toolchain@master[\s\S]*?toolchain: 1\.100\.0[\s\S]*?targets: wasm32-unknown-unknown/,
  );
  assert.match(deployDemo, /uses: Swatinem\/rust-cache@v2/);
  assert.match(deployDemo, /uses: actions\/setup-node@v4[\s\S]*?node-version: 22[\s\S]*?cache: npm/);
  assert.match(deployDemo, /uses: actions\/cache@v4[\s\S]*?path: ~\/\.cache\/worker-build/);

  assert.deepEqual(commands(deployDemo, 'npm ci'), ['npm ci']);
  assert.deepEqual(commands(deployDemo, 'cargo install worker-build'), [
    'cargo install worker-build@0.9.0 --locked',
  ]);
  assert.deepEqual(commands(deployDemo, 'npm run check:toolchain:installed'), [
    'npm run check:toolchain:installed',
  ]);
  assert.deepEqual(commands(deployDemo, 'npm run render:check'), ['npm run render:check']);
  assert.deepEqual(commands(deployDemo, 'npm run build'), ['npm run build']);
});

test('deploy-demo builds temporary wrangler.demo.json, migrates D1, deploys, cleans up, and runs live checks', () => {
  const deployDemo = job(release, 'deploy-demo');
  for (const snippet of [
    'wrangler.jsonc',
    'delete cfg.build;',
    'cfg.d1_databases[0].database_id = process.env.SWS_DEMO_D1_DATABASE_ID;',
    'pattern: "solo-demo.jcusoftware.com", custom_domain: true',
    'BUILD_VERSION="${BUILD_VERSION#v}"',
    'cfg.vars.BUILD_VERSION = process.env.BUILD_VERSION;',
    'cfg.vars.TURNSTILE_SITE_KEY = process.env.SWS_DEMO_TURNSTILE_SITE_KEY;',
    'cfg.vars.ALLOWED_HOSTNAMES = "solo-demo.jcusoftware.com";',
    'wrangler.demo.json',
  ]) {
    assert.ok(deployDemo.includes(snippet), `deploy-demo missing config transform snippet: ${snippet}`);
  }

  assert.deepEqual(commands(deployDemo, 'npx wrangler d1 migrations apply'), [
    'npx wrangler d1 migrations apply DB --remote -c wrangler.demo.json',
  ]);
  assert.deepEqual(commands(deployDemo, 'npx wrangler deploy'), [
    'npx wrangler deploy -c wrangler.demo.json',
  ]);
  assert.match(
    deployDemo,
    /Clean up temporary wrangler\.demo\.json\n\s+if: always\(\) && steps\.demo_config\.outputs\.enabled == 'true'\n\s+run: rm -f wrangler\.demo\.json/,
  );

  const migrateIdx = deployDemo.indexOf('npx wrangler d1 migrations apply DB --remote -c wrangler.demo.json');
  const deployCmdIdx = deployDemo.indexOf('npx wrangler deploy -c wrangler.demo.json');
  const healthIdx = deployDemo.indexOf('curl -sf https://solo-demo.jcusoftware.com/api/health');
  assert.ok(migrateIdx !== -1 && deployCmdIdx > migrateIdx, 'D1 migrations must run before wrangler deploy');
  assert.ok(healthIdx > deployCmdIdx, 'smoke checks must run after wrangler deploy');

  assert.deepEqual(commands(deployDemo, 'curl -sf https://'), [
    'curl -sf https://solo-demo.jcusoftware.com/api/health',
  ]);
  assert.deepEqual(commands(deployDemo, 'curl -sfI https://'), [
    'curl -sfI https://solo-demo.jcusoftware.com/takeout',
  ]);
  assert.deepEqual(commands(deployDemo, 'node core/tools/check-headers.mjs'), [
    'node core/tools/check-headers.mjs --url https://solo-demo.jcusoftware.com',
  ]);
});

test('release-publish packs @solo-website-system/* tarballs and gates npm publish on NPM_TOKEN', () => {
  const publish = job(release, 'release-publish');
  for (const pkg of ['ir-types', 'studio-engine', 'canvas-bridge', 'studio-client', 'inspector-kit']) {
    assert.ok(publish.includes(pkg), `release-publish missing package ${pkg}`);
  }
  assert.ok(publish.includes('npm pack'));
  assert.ok(publish.includes('SHA256SUMS.txt'));
  assert.ok(publish.includes('NPM_TOKEN'));
  assert.ok(publish.includes('npm publish "$tgz" --access public'));
});

test('release verify runs check-version-sync.mjs for v* tags', () => {
  assert.deepEqual(commands(verify, 'node scripts/check-version-sync.mjs'), [
    'node scripts/check-version-sync.mjs --expect "$tag" --tag-family v',
  ]);
});
