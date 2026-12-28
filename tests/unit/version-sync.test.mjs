// Unit and end-to-end tests for scripts/check-version-sync.mjs,
// scripts/setup-hooks.mjs, and .githooks/pre-push tag/version enforcement.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { checkVersionSync } from '../../scripts/check-version-sync.mjs';
import { setupHooks } from '../../scripts/setup-hooks.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');
const prePushHookSrc = path.join(repoRoot, '.githooks/pre-push');
const versionSyncSrc = path.join(repoRoot, 'scripts/check-version-sync.mjs');

const WORKSPACE_PKGS = [
  'canvas-bridge',
  'inspector-kit',
  'ir-types',
  'studio-client',
  'studio-engine',
];

function writeFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content);
}

function makeFixtureRepo(t, { version = '0.6.0', changelog = `## [${version}] - 2026-12-27\n` } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-ver-sync-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  writeFile(
    dir,
    'Cargo.toml',
    `[workspace]
members = [
    "crates/sws-ir",
    "packs/hospitality/crate",
]
resolver = "3"

[workspace.package]
version = "${version}"
edition = "2024"
`,
  );

  writeFile(
    dir,
    'crates/sws-ir/Cargo.toml',
    `[package]
name = "sws-ir"
version.workspace = true
edition = "2024"
`,
  );

  writeFile(
    dir,
    'packs/hospitality/crate/Cargo.toml',
    `[package]
name = "sws-pack-hospitality"
version.workspace = true
edition = "2024"
`,
  );

  writeFile(
    dir,
    'Cargo.lock',
    `version = 4

[[package]]
name = "heck"
version = "0.5.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "sws-ir"
version = "${version}"

[[package]]
name = "sws-pack-hospitality"
version = "${version}"
`,
  );

  writeFile(dir, 'package.json', JSON.stringify({ name: 'solo-website-system', version }, null, 2));
  writeFile(
    dir,
    'package-lock.json',
    JSON.stringify(
      {
        name: 'solo-website-system',
        version,
        lockfileVersion: 3,
        packages: { '': { name: 'solo-website-system', version } },
      },
      null,
      2,
    ),
  );
  writeFile(
    dir,
    'apps/builder/package.json',
    JSON.stringify(
      {
        name: '@solo-website-system/builder',
        version,
        dependencies: {
          '@solo-website-system/canvas-bridge': version,
          '@solo-website-system/inspector-kit': version,
          '@solo-website-system/studio-client': version,
          '@solo-website-system/studio-engine': version,
          preact: '^11.2.0',
        },
      },
      null,
      2,
    ),
  );

  for (const pkg of WORKSPACE_PKGS) {
    writeFile(
      dir,
      `packages/@solo-website-system/${pkg}/package.json`,
      JSON.stringify({ name: `@solo-website-system/${pkg}`, version }, null, 2),
    );
  }

  writeFile(dir, 'CHANGELOG.md', `# Changelog\n\n## [Unreleased]\n\n${changelog}`);
  return dir;
}

function initGitRepo(dir, signingKeyPath = null) {
  const git = (args) =>
    execFileSync('git', args, {
      cwd: dir,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
    }).trim();

  git(['init', '-b', 'main']);
  git(['config', 'user.name', 'Test User']);
  git(['config', 'user.email', 'test@example.com']);
  git(['config', 'commit.gpgsign', 'false']);
  if (signingKeyPath) {
    git(['config', 'gpg.format', 'ssh']);
    git(['config', 'user.signingkey', signingKeyPath]);
    git(['config', 'tag.gpgsign', 'true']);
  }
  return git;
}

function runPrePush(dir, stdinLine, env = {}) {
  const hookPath = path.join(dir, '.githooks/pre-push');
  return spawnSync('sh', [hookPath, 'origin', 'https://example.invalid/repo.git'], {
    cwd: dir,
    input: `${stdinLine}\n`,
    encoding: 'utf8',
    env: { ...process.env, ...env },
  });
}

test('live repository passes checkVersionSync at current version', () => {
  const res = checkVersionSync({ root: repoRoot });
  assert.equal(res.ok, true, res.problems.join('\n'));
  assert.equal(res.version, '0.6.0');
  assert.ok(res.checked.length >= 20);

  const explicit = checkVersionSync({ root: repoRoot, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(explicit.ok, true, explicit.problems.join('\n'));
});

test('fixture repo passes and ignores third-party Cargo.lock versions', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(res.ok, true, res.problems.join('\n'));
});

test('detects Cargo.toml mismatch', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  writeFile(
    dir,
    'Cargo.toml',
    fs.readFileSync(path.join(dir, 'Cargo.toml'), 'utf8').replace('0.6.0', '0.5.0'),
  );
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(res.ok, false);
  assert.ok(res.problems.some((p) => p.includes('Cargo.toml') && p.includes('0.5.0')));
});

test('detects Cargo.lock workspace crate drift', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  const lock = fs.readFileSync(path.join(dir, 'Cargo.lock'), 'utf8');
  writeFile(
    dir,
    'Cargo.lock',
    lock.replace('name = "sws-ir"\nversion = "0.6.0"', 'name = "sws-ir"\nversion = "0.5.0"'),
  );
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(res.ok, false);
  assert.ok(res.problems.some((p) => p.includes('Cargo.lock: sws-ir') && p.includes('0.5.0')));
});

test('detects root package.json mismatch', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  writeFile(dir, 'package.json', JSON.stringify({ name: 'solo-website-system', version: '0.5.0' }));
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(res.ok, false);
  assert.ok(res.problems.some((p) => p.includes('package.json')));
});

test('detects package-lock.json top-level and packages[""] mismatches', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  writeFile(
    dir,
    'package-lock.json',
    JSON.stringify({
      name: 'solo-website-system',
      version: '0.5.0',
      packages: { '': { name: 'solo-website-system', version: '0.5.9' } },
    }),
  );
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(res.ok, false);
  assert.ok(res.problems.some((p) => p.includes('package-lock.json: version')));
  assert.ok(res.problems.some((p) => p.includes('package-lock.json: packages[""].version')));
});

test('detects apps/builder/package.json version and internal dependency drift', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  writeFile(
    dir,
    'apps/builder/package.json',
    JSON.stringify({
      name: '@solo-website-system/builder',
      version: '0.5.0',
      dependencies: {
        '@solo-website-system/canvas-bridge': '0.5.0',
        '@solo-website-system/inspector-kit': '0.6.0',
      },
    }),
  );
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(res.ok, false);
  assert.ok(res.problems.some((p) => p.includes('apps/builder/package.json: version')));
  assert.ok(
    res.problems.some((p) => p.includes('apps/builder/package.json: dependencies.@solo-website-system/canvas-bridge')),
  );
});

test('detects @solo-website-system/* package version mismatch', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  writeFile(
    dir,
    'packages/@solo-website-system/ir-types/package.json',
    JSON.stringify({ name: '@solo-website-system/ir-types', version: '0.5.0' }),
  );
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(res.ok, false);
  assert.ok(res.problems.some((p) => p.includes('packages/@solo-website-system/ir-types/package.json')));
});

test('requires CHANGELOG heading for stable v* tags but not pre-releases', (t) => {
  const stableDir = makeFixtureRepo(t, { version: '0.6.0', changelog: '' });
  const stableRes = checkVersionSync({ root: stableDir, expect: '0.6.0', tagFamily: 'v' });
  assert.equal(stableRes.ok, false);
  assert.ok(stableRes.problems.some((p) => p.includes('CHANGELOG.md')));

  const preDir = makeFixtureRepo(t, { version: '0.7.0-alpha.1', changelog: '' });
  const preRes = checkVersionSync({ root: preDir, expect: '0.7.0-alpha.1', tagFamily: 'v' });
  assert.equal(preRes.ok, true, preRes.problems.join('\n'));
});

test('pack-hospitality-v checks Cargo.toml, pack Cargo.toml, and Cargo.lock', (t) => {
  const dir = makeFixtureRepo(t, { version: '0.6.0' });
  assert.equal(
    checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'pack-hospitality-v' }).ok,
    true,
  );
  const lock = fs.readFileSync(path.join(dir, 'Cargo.lock'), 'utf8');
  writeFile(
    dir,
    'Cargo.lock',
    lock.replace(
      'name = "sws-pack-hospitality"\nversion = "0.6.0"',
      'name = "sws-pack-hospitality"\nversion = "0.5.0"',
    ),
  );
  const res = checkVersionSync({ root: dir, expect: '0.6.0', tagFamily: 'pack-hospitality-v' });
  assert.equal(res.ok, false);
  assert.ok(res.problems.some((p) => p.includes('sws-pack-hospitality')));
});

test('pre-push hook enforces tag annotations, signatures, and full version sync', (t) => {
  const keyDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-ssh-test-'));
  t.after(() => fs.rmSync(keyDir, { recursive: true, force: true }));
  const keyPath = path.join(keyDir, 'id_ed25519');
  execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-f', keyPath]);

  const dir = makeFixtureRepo(t, { version: '0.5.0', changelog: '## [0.5.0] - 2026-12-25\n' });
  fs.mkdirSync(path.join(dir, '.githooks'), { recursive: true });
  fs.copyFileSync(prePushHookSrc, path.join(dir, '.githooks/pre-push'));
  fs.chmodSync(path.join(dir, '.githooks/pre-push'), 0o755);
  fs.mkdirSync(path.join(dir, 'scripts'), { recursive: true });
  fs.copyFileSync(versionSyncSrc, path.join(dir, 'scripts/check-version-sync.mjs'));

  const git = initGitRepo(dir, keyPath);
  const zero = '0000000000000000000000000000000000000000';

  const commitAll = (msg) => {
    git(['add', '.']);
    git(['commit', '-q', '-m', msg]);
    return git(['rev-parse', 'HEAD']);
  };

  // Commit 1: all 0.5.0
  commitAll('release 0.5.0');

  // 1. Lightweight v0.6.0 tag rejected.
  git(['-c', 'tag.gpgsign=false', 'tag', 'v0.6.0-lw']);
  const lwSha = git(['rev-parse', 'refs/tags/v0.6.0-lw']);
  let res = runPrePush(dir, `refs/tags/v0.6.0 ${lwSha} refs/tags/v0.6.0 ${zero}`);
  assert.notEqual(res.status, 0);
  assert.match(res.stderr, /lightweight tag/);

  // 2. Unsigned annotated v0.6.0 tag rejected.
  git(['-c', 'tag.gpgsign=false', 'tag', '-a', '-m', 'unsigned', 'v0.6.0-unsigned']);
  const unsignedSha = git(['rev-parse', 'refs/tags/v0.6.0-unsigned']);
  res = runPrePush(dir, `refs/tags/v0.6.0 ${unsignedSha} refs/tags/v0.6.0 ${zero}`);
  assert.notEqual(res.status, 0);
  assert.match(res.stderr, /not signed/);

  // 3. Signed annotated v0.6.0 tag pointing at 0.5.0 tree rejected (exact real-world failure mode).
  git(['tag', '-s', '-m', 'mismatched', 'v0.6.0-bad']);
  const badSha = git(['rev-parse', 'refs/tags/v0.6.0-bad']);
  res = runPrePush(dir, `refs/tags/v0.6.0 ${badSha} refs/tags/v0.6.0 ${zero}`);
  assert.notEqual(res.status, 0);
  assert.match(res.stderr, /VERSION SYNC ERROR:/);
  assert.match(res.stderr, /Cargo\.toml/);
  assert.match(res.stderr, /CHANGELOG\.md/);

  // 4. Cargo bumped to 0.6.0 + CHANGELOG present, but ir-types still 0.5.0 -> rejected.
  const syncedDir = makeFixtureRepo(t, { version: '0.6.0' });
  fs.rmSync(path.join(dir, 'Cargo.toml'));
  fs.cpSync(syncedDir, dir, { recursive: true });
  writeFile(
    dir,
    'packages/@solo-website-system/ir-types/package.json',
    JSON.stringify({ name: '@solo-website-system/ir-types', version: '0.5.0' }),
  );
  commitAll('partial bump');
  git(['tag', '-s', '-m', 'partial', 'v0.6.0-partial']);
  const partialSha = git(['rev-parse', 'refs/tags/v0.6.0-partial']);
  res = runPrePush(dir, `refs/tags/v0.6.0 ${partialSha} refs/tags/v0.6.0 ${zero}`);
  assert.notEqual(res.status, 0);
  assert.match(res.stderr, /packages\/@solo-website-system\/ir-types\/package\.json/);

  // 5. Missing CHANGELOG heading for stable v0.6.0 -> rejected.
  writeFile(
    dir,
    'packages/@solo-website-system/ir-types/package.json',
    JSON.stringify({ name: '@solo-website-system/ir-types', version: '0.6.0' }),
  );
  writeFile(dir, 'CHANGELOG.md', '# Changelog\n\n## [Unreleased]\n');
  commitAll('no changelog');
  git(['tag', '-s', '-m', 'no changelog', 'v0.6.0-nochangelog']);
  const noChangelogSha = git(['rev-parse', 'refs/tags/v0.6.0-nochangelog']);
  res = runPrePush(dir, `refs/tags/v0.6.0 ${noChangelogSha} refs/tags/v0.6.0 ${zero}`);
  assert.notEqual(res.status, 0);
  assert.match(res.stderr, /CHANGELOG\.md/);

  // 6. Fully synced signed annotated v0.6.0 tag -> accepted.
  writeFile(dir, 'CHANGELOG.md', '# Changelog\n\n## [Unreleased]\n\n## [0.6.0] - 2026-12-27\n');
  commitAll('release 0.6.0');
  git(['tag', '-s', '-m', 'Release v0.6.0', 'v0.6.0']);
  const goodSha = git(['rev-parse', 'refs/tags/v0.6.0']);
  res = runPrePush(dir, `refs/tags/v0.6.0 ${goodSha} refs/tags/v0.6.0 ${zero}`);
  assert.equal(res.status, 0, res.stderr);
  assert.match(res.stdout, /RELEASE GUARD: v0\.6\.0 matches workspace version 0\.6\.0/);
});

test('setupHooks respects CI, configures unset repos, and preserves custom hooksPath without --force', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-hooks-test-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const git = initGitRepo(dir);

  assert.equal(setupHooks({ cwd: dir, force: false, env: { CI: 'true' } }).status, 'skipped-ci');
  assert.equal(setupHooks({ cwd: dir, force: false, env: { GITHUB_ACTIONS: 'true' } }).status, 'skipped-ci');

  assert.equal(setupHooks({ cwd: dir, force: false, env: {} }).status, 'configured');
  assert.equal(git(['config', '--local', '--get', 'core.hooksPath']), '.githooks');
  assert.equal(setupHooks({ cwd: dir, force: false, env: {} }).status, 'already-configured');

  git(['config', '--local', 'core.hooksPath', '.custom-hooks']);
  const preserved = setupHooks({ cwd: dir, force: false, env: {} });
  assert.equal(preserved.status, 'skipped-custom');
  assert.equal(git(['config', '--local', '--get', 'core.hooksPath']), '.custom-hooks');

  assert.equal(setupHooks({ cwd: dir, force: true, env: {} }).status, 'configured');
  assert.equal(git(['config', '--local', '--get', 'core.hooksPath']), '.githooks');
});
