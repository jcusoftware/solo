#!/usr/bin/env node
// Activate repository git hooks (`core.hooksPath = .githooks`).
//
// Invoked automatically by npm `prepare` (silent no-op in CI, non-git dirs, or
// when a custom `core.hooksPath` is already configured) and explicitly via
// `npm run setup:hooks` (`--force`).
import { execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

function runGit(cwd, args) {
  return execFileSync('git', args, {
    cwd,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  }).trim();
}

export function setupHooks({
  cwd = process.cwd(),
  force = false,
  env = process.env,
} = {}) {
  if (!force) {
    if (env.CI || env.GITHUB_ACTIONS) {
      return { status: 'skipped-ci', message: null };
    }
    let insideWorkTree;
    try {
      insideWorkTree = runGit(cwd, ['rev-parse', '--is-inside-work-tree']);
    } catch {
      return { status: 'skipped-no-git', message: null };
    }
    if (insideWorkTree !== 'true') {
      return { status: 'skipped-no-git', message: null };
    }

    let current = '';
    try {
      current = runGit(cwd, ['config', '--local', '--get', 'core.hooksPath']);
    } catch {
      current = '';
    }

    if (current === '.githooks') {
      return { status: 'already-configured', message: null };
    }
    if (current) {
      return {
        status: 'skipped-custom',
        message: `setup-hooks: leaving existing core.hooksPath='${current}' unchanged (run 'npm run setup:hooks' to override).`,
      };
    }
  }

  runGit(cwd, ['config', 'core.hooksPath', '.githooks']);
  return {
    status: 'configured',
    message: 'setup-hooks: configured git core.hooksPath = .githooks',
  };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const force = process.argv.includes('--force');
  try {
    const res = setupHooks({ force });
    if (res.message) console.log(res.message);
  } catch (err) {
    const detail = err.stderr ? err.stderr.toString().trim() : err.message;
    console.error(`setup-hooks ERROR: ${detail}`);
    process.exit(1);
  }
}
