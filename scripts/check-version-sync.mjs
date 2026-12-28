#!/usr/bin/env node
// Verify release version parity across Cargo manifests, Cargo.lock, npm manifests,
// internal @solo-website-system/* dependency pins, and CHANGELOG.md.
//
// Zero external dependencies. Supports working-tree checks and git tree checks (`--ref`)
// so `.githooks/pre-push`, `npm run verify`, and `release.yml` share one source of truth.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');
const INTERNAL_SCOPE = '@solo-website-system/';
const PACKAGES_DIR = 'packages/@solo-website-system';

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function getSection(toml, header) {
  const lines = toml.split(/\r?\n/);
  const target = `[${header}]`;
  let inSection = false;
  const collected = [];
  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith('[')) {
      if (inSection) break;
      if (trimmed === target) {
        inSection = true;
        continue;
      }
    }
    if (inSection) collected.push(line);
  }
  return inSection ? collected.join('\n') : null;
}

function parseTomlStringValue(section, key) {
  if (!section) return null;
  const pattern = new RegExp(`^\\s*${escapeRegExp(key)}\\s*=\\s*"([^"]*)"`, 'm');
  const match = section.match(pattern);
  return match ? match[1] : null;
}

function parseWorkspaceMembers(cargoToml) {
  const section = getSection(cargoToml, 'workspace');
  if (!section) return [];
  const match = section.match(/^\s*members\s*=\s*\[([\s\S]*?)\]/m);
  if (!match) return [];
  const members = [];
  for (const rawLine of match[1].split(/\r?\n/)) {
    const withoutComment = rawLine.replace(/#.*$/, '');
    for (const item of withoutComment.matchAll(/"([^"]+)"/g)) {
      members.push(item[1]);
    }
  }
  return members;
}

function parsePackageVersionSpec(memberCargoToml) {
  const pkgSection = getSection(memberCargoToml, 'package');
  if (!pkgSection) return { name: null, usesWorkspace: false, version: null };
  const name = parseTomlStringValue(pkgSection, 'name');
  const usesWorkspace =
    /^\s*version\.workspace\s*=\s*true\b/m.test(pkgSection) ||
    /^\s*version\s*=\s*\{\s*workspace\s*=\s*true\b/m.test(pkgSection);
  const version = parseTomlStringValue(pkgSection, 'version');
  return { name, usesWorkspace, version };
}

function parseLockfileWorkspacePackages(cargoLock) {
  const blocks = cargoLock.split(/^\[\[package\]\]\s*$/m).slice(1);
  const entries = new Map();
  for (const block of blocks) {
    // Only workspace members omit `source = ...`.
    if (/^\s*source\s*=/m.test(block)) continue;
    const name = parseTomlStringValue(block, 'name');
    const version = parseTomlStringValue(block, 'version');
    if (!name) continue;
    const list = entries.get(name) ?? [];
    list.push(version);
    entries.set(name, list);
  }
  return entries;
}

function createReader({ root, ref }) {
  const git = (args) =>
    execFileSync('git', args, {
      cwd: root,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
    });

  if (ref) {
    return {
      readText(relPath) {
        try {
          return git(['show', `${ref}:${relPath}`]);
        } catch {
          return null;
        }
      },
      listSubdirs(relDir) {
        try {
          const out = git(['ls-tree', '-d', '--name-only', ref, `${relDir}/`]);
          return out
            .split(/\r?\n/)
            .map((line) => line.trim())
            .filter(Boolean)
            .sort();
        } catch {
          return [];
        }
      },
    };
  }

  return {
    readText(relPath) {
      const fullPath = path.join(root, relPath);
      if (!fs.existsSync(fullPath)) return null;
      return fs.readFileSync(fullPath, 'utf8');
    },
    listSubdirs(relDir) {
      const fullDir = path.join(root, relDir);
      if (!fs.existsSync(fullDir)) return [];
      return fs
        .readdirSync(fullDir, { withFileTypes: true })
        .filter((d) => d.isDirectory())
        .map((d) => `${relDir}/${d.name}`)
        .sort();
    },
  };
}

function parseJson(reader, relPath, problems) {
  const raw = reader.readText(relPath);
  if (raw === null) {
    problems.push(`missing ${relPath}`);
    return null;
  }
  try {
    return JSON.parse(raw);
  } catch (err) {
    problems.push(`${relPath}: invalid JSON (${err.message})`);
    return null;
  }
}

function checkInternalDeps(pkg, relPath, expected, problems, checked) {
  for (const field of ['dependencies', 'devDependencies', 'peerDependencies']) {
    const deps = pkg[field];
    if (!deps || typeof deps !== 'object') continue;
    for (const [depName, depVersion] of Object.entries(deps)) {
      if (!depName.startsWith(INTERNAL_SCOPE)) continue;
      if (depVersion !== expected) {
        problems.push(
          `${relPath}: ${field}.${depName} is '${depVersion}', expected '${expected}'`,
        );
      } else {
        checked.push(`${relPath}:${field}.${depName}=${depVersion}`);
      }
    }
  }
}

function checkWorkspaceMember(reader, memberDir, expected, problems, checked) {
  const cargoPath = `${memberDir}/Cargo.toml`;
  const raw = reader.readText(cargoPath);
  if (raw === null) {
    problems.push(`missing workspace member manifest ${cargoPath}`);
    return null;
  }
  const spec = parsePackageVersionSpec(raw);
  if (!spec.name) {
    problems.push(`${cargoPath}: missing [package] name`);
    return null;
  }
  if (spec.usesWorkspace) {
    checked.push(`${cargoPath}:version.workspace=true`);
  } else if (spec.version === expected) {
    checked.push(`${cargoPath}:version=${spec.version}`);
  } else {
    problems.push(
      `${cargoPath}: version is '${spec.version ?? '(missing)'}', expected workspace inheritance or '${expected}'`,
    );
  }
  return spec.name;
}

function checkLockfileCrate(lockEntries, crateName, expected, problems, checked) {
  const versions = lockEntries.get(crateName);
  if (!versions || versions.length === 0) {
    problems.push(`Cargo.lock: missing workspace package entry for '${crateName}'`);
    return;
  }
  if (versions.length > 1) {
    problems.push(
      `Cargo.lock: multiple workspace entries for '${crateName}' (${versions.join(', ')})`,
    );
    return;
  }
  const actual = versions[0];
  if (actual !== expected) {
    problems.push(`Cargo.lock: ${crateName} version is '${actual ?? '(missing)'}', expected '${expected}'`);
  } else {
    checked.push(`Cargo.lock:${crateName}=${actual}`);
  }
}

export function checkVersionSync({
  root = repoRoot,
  ref = null,
  expect = null,
  tagFamily = 'v',
} = {}) {
  const normalizedFamily = tagFamily === 'pack-hospitality-v' ? 'pack-hospitality-v' : 'v';
  if (tagFamily !== 'v' && tagFamily !== 'pack-hospitality-v') {
    return {
      ok: false,
      version: null,
      checked: [],
      problems: [`invalid --tag-family '${tagFamily}' (expected 'v' or 'pack-hospitality-v')`],
    };
  }

  const reader = createReader({ root, ref });
  const problems = [];
  const checked = [];

  const cargoToml = reader.readText('Cargo.toml');
  if (cargoToml === null) {
    return {
      ok: false,
      version: null,
      checked,
      problems: ['missing Cargo.toml'],
    };
  }

  const wsSection = getSection(cargoToml, 'workspace.package');
  const wsVersion = parseTomlStringValue(wsSection, 'version');
  if (!wsVersion) {
    return {
      ok: false,
      version: null,
      checked,
      problems: ['Cargo.toml: cannot read [workspace.package] version'],
    };
  }

  const expected = expect ?? wsVersion;
  if (wsVersion !== expected) {
    problems.push(`Cargo.toml: [workspace.package] version is '${wsVersion}', expected '${expected}'`);
  } else {
    checked.push(`Cargo.toml:${wsVersion}`);
  }

  const cargoLock = reader.readText('Cargo.lock');
  const lockEntries = cargoLock === null ? null : parseLockfileWorkspacePackages(cargoLock);
  if (cargoLock === null) {
    problems.push('missing Cargo.lock');
  }

  if (normalizedFamily === 'pack-hospitality-v') {
    const crateName = checkWorkspaceMember(
      reader,
      'packs/hospitality/crate',
      expected,
      problems,
      checked,
    );
    if (lockEntries && crateName) {
      checkLockfileCrate(lockEntries, crateName, expected, problems, checked);
    }
    return { ok: problems.length === 0, version: expected, checked, problems };
  }

  // Full `v*` release / working-tree checks.
  const members = parseWorkspaceMembers(cargoToml);
  if (members.length === 0) {
    problems.push('Cargo.toml: no [workspace] members found');
  } else {
    for (const memberDir of members) {
      const crateName = checkWorkspaceMember(reader, memberDir, expected, problems, checked);
      if (lockEntries && crateName) {
        checkLockfileCrate(lockEntries, crateName, expected, problems, checked);
      }
    }
  }

  const rootPkg = parseJson(reader, 'package.json', problems);
  if (rootPkg) {
    if (rootPkg.version !== expected) {
      problems.push(`package.json: version is '${rootPkg.version}', expected '${expected}'`);
    } else {
      checked.push(`package.json:${rootPkg.version}`);
    }
  }

  const lockJson = parseJson(reader, 'package-lock.json', problems);
  if (lockJson) {
    if (lockJson.version !== expected) {
      problems.push(`package-lock.json: version is '${lockJson.version}', expected '${expected}'`);
    } else {
      checked.push(`package-lock.json:${lockJson.version}`);
    }
    const rootEntryVer = lockJson.packages?.['']?.version;
    if (rootEntryVer !== expected) {
      problems.push(
        `package-lock.json: packages[""].version is '${rootEntryVer}', expected '${expected}'`,
      );
    } else {
      checked.push(`package-lock.json:packages[""]=${rootEntryVer}`);
    }
  }

  const builderPkgPath = 'apps/builder/package.json';
  const builderPkg = parseJson(reader, builderPkgPath, problems);
  if (builderPkg) {
    if (builderPkg.version !== expected) {
      problems.push(`${builderPkgPath}: version is '${builderPkg.version}', expected '${expected}'`);
    } else {
      checked.push(`${builderPkgPath}:${builderPkg.version}`);
    }
    checkInternalDeps(builderPkg, builderPkgPath, expected, problems, checked);
  }

  const pkgDirs = reader.listSubdirs(PACKAGES_DIR);
  if (pkgDirs.length === 0) {
    problems.push(`${PACKAGES_DIR}: no workspace packages found`);
  } else {
    for (const pkgDir of pkgDirs) {
      const pkgPath = `${pkgDir}/package.json`;
      const pkg = parseJson(reader, pkgPath, problems);
      if (!pkg) continue;
      if (pkg.version !== expected) {
        problems.push(`${pkgPath}: version is '${pkg.version}', expected '${expected}'`);
      } else {
        checked.push(`${pkgPath}:${pkg.version}`);
      }
      checkInternalDeps(pkg, pkgPath, expected, problems, checked);
    }
  }

  // Stable `v*` release tags (no SemVer pre-release `-` suffix) must have a CHANGELOG entry.
  if (expect !== null && !expected.includes('-')) {
    const changelog = reader.readText('CHANGELOG.md');
    if (changelog === null) {
      problems.push('missing CHANGELOG.md');
    } else {
      const headingPattern = new RegExp(`^## \\[${escapeRegExp(expected)}\\](\\s|$)`, 'm');
      if (!headingPattern.test(changelog)) {
        problems.push(`CHANGELOG.md: missing '## [${expected}]' section for stable release v${expected}`);
      } else {
        checked.push(`CHANGELOG.md:[${expected}]`);
      }
    }
  }

  return { ok: problems.length === 0, version: expected, checked, problems };
}

function parseCliArgs(argv) {
  const opts = { root: repoRoot, ref: null, expect: null, tagFamily: 'v' };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--root' || arg === '--ref' || arg === '--expect' || arg === '--tag-family') {
      const value = argv[i + 1];
      if (value === undefined) {
        throw new Error(`missing value for ${arg}`);
      }
      i += 1;
      if (arg === '--root') opts.root = path.resolve(value);
      else if (arg === '--ref') opts.ref = value;
      else if (arg === '--expect') opts.expect = value;
      else opts.tagFamily = value;
    } else {
      throw new Error(`unknown argument: ${arg}`);
    }
  }
  return opts;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  let opts;
  try {
    opts = parseCliArgs(process.argv.slice(2));
  } catch (err) {
    console.error(`VERSION SYNC ERROR: ${err.message}`);
    process.exit(1);
  }
  const res = checkVersionSync(opts);
  if (!res.ok) {
    for (const problem of res.problems) {
      console.error(`VERSION SYNC ERROR: ${problem}`);
    }
    const target = opts.expect ? `v${opts.expect}` : (res.version ?? 'workspace version');
    console.error(
      `Fix: bump all workspace manifests (and CHANGELOG.md for stable v* releases) to ${target} in a release PR, re-tag on that commit, and run 'npm run check:version-sync'.`,
    );
    process.exit(1);
  }
  const refNote = opts.ref ? ` at ${opts.ref}` : '';
  console.log(
    `check:version-sync OK (version ${res.version}${refNote}, ${res.checked.length} checks passed)`,
  );
}
