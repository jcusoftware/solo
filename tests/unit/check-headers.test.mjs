import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import {
  parseHeadersFile,
  parseRustConst,
  compare,
  opt,
  PQC_GROUPS,
  isPqcGroup,
  checkPqcTls,
} from '../../core/tools/check-headers.mjs';

describe('parseHeadersFile', () => {
  it('parses only the requested block while ignoring comments and blank lines', () => {
    const src = `
# Global headers
/*
  Strict-Transport-Security: max-age=63072000
  # Inline comment
  X-Frame-Options: DENY

/styles.css
  Cache-Control: public, max-age=3600
`;
    assert.deepEqual(parseHeadersFile(src), [
      ['Strict-Transport-Security', 'max-age=63072000'],
      ['X-Frame-Options', 'DENY'],
    ]);
    assert.deepEqual(parseHeadersFile(src, '/styles.css'), [
      ['Cache-Control', 'public, max-age=3600'],
    ]);
  });

  it('parses core/public/_headers cleanly', () => {
    const src = readFileSync(resolve(process.cwd(), 'core/public/_headers'), 'utf8');
    const parsed = parseHeadersFile(src, '/*');
    assert.ok(parsed.length >= 7);
    assert.ok(parsed.some(([k, v]) => k === 'X-Frame-Options' && v === 'DENY'));
  });
});

describe('parseRustConst', () => {
  it('parses Rust tuple slices and unescapes quoted strings', () => {
    const rust = `
pub const SECURITY_HEADERS: &[(&str, &str)] = &[
    ("X-Frame-Options", "DENY"),
    (
        "Content-Security-Policy",
        "default-src 'self'; report-to \\"csp\\"",
    ),
];
`;
    assert.deepEqual(parseRustConst(rust), [
      ['X-Frame-Options', 'DENY'],
      ['Content-Security-Policy', 'default-src \'self\'; report-to "csp"'],
    ]);
  });

  it('throws when the requested constant is absent or malformed', () => {
    assert.throws(() => parseRustConst('pub const OTHER: u8 = 1;'), /not found/);
    assert.throws(() => parseRustConst('pub const SECURITY_HEADERS = 1;'), /unexpected shape/);
  });

  it('matches core/public/_headers against crates/sws-security/src/headers.rs', () => {
    const fileHeaders = parseHeadersFile(
      readFileSync(resolve(process.cwd(), 'core/public/_headers'), 'utf8'),
    );
    const rustHeaders = parseRustConst(
      readFileSync(resolve(process.cwd(), 'crates/sws-security/src/headers.rs'), 'utf8'),
    );
    assert.deepEqual(compare(rustHeaders, fileHeaders, '_headers vs headers.rs'), []);
    assert.deepEqual(compare(fileHeaders, rustHeaders, 'headers.rs vs _headers'), []);
  });

  it('parses each named profile const exactly as its golden profiles/*.headers file (#180)', () => {
    const rust = readFileSync(resolve(process.cwd(), 'crates/sws-security/src/headers.rs'), 'utf8');
    for (const [name, file] of [
      ['STUDIO_HEADERS', 'studio'],
      ['STUDIO_FORM_HEADERS', 'studio-form'],
      ['PREVIEW_HEADERS', 'preview'],
      ['CANVAS_HEADERS', 'canvas'],
      ['IMPORT_REFERENCE_HEADERS', 'import-reference'],
    ]) {
      const golden = parseHeadersFile(
        readFileSync(resolve(process.cwd(), `crates/sws-security/profiles/${file}.headers`), 'utf8'),
      );
      assert.deepEqual(parseRustConst(rust, name), golden, `${name} vs profiles/${file}.headers`);
    }
    // The default (site) const is still the first match, unaffected by the new consts.
    assert.equal(parseRustConst(rust).find(([k]) => k === 'X-Frame-Options')?.[1], 'DENY');
    assert.match(
      parseRustConst(rust).find(([k]) => k === 'Content-Security-Policy')[1],
      /challenges\.cloudflare\.com/,
    );
  });

  it('pins import-reference.headers CSP to INERT_REFERENCE_CSP plus frame-ancestors none (#87)', () => {
    const reference = readFileSync(
      resolve(process.cwd(), 'crates/sws-import/src/reference.rs'),
      'utf8',
    );
    const match = reference.match(/pub const INERT_REFERENCE_CSP: &str = "([^"]+)";/);
    assert.ok(match, 'INERT_REFERENCE_CSP const not found in crates/sws-import/src/reference.rs');
    const golden = parseHeadersFile(
      readFileSync(resolve(process.cwd(), 'crates/sws-security/profiles/import-reference.headers'), 'utf8'),
    );
    const goldenCsp = golden.find(([k]) => k === 'Content-Security-Policy')?.[1];
    assert.ok(goldenCsp, 'Content-Security-Policy missing from import-reference.headers');
    const directives = (csp) => csp.split(';').map((d) => d.trim()).filter(Boolean);
    const metaDirs = directives(match[1]);
    const goldenDirs = directives(goldenCsp);
    // The srcdoc meta CSP deliberately omits frame-ancestors (the sandbox=""
    // iframe is never framed by anyone); the golden header copy adds exactly
    // frame-ancestors 'none' on top of the meta CSP directives. Any loosening
    // of either copy (e.g. img-src data: -> img-src *) must fail here.
    assert.ok(!metaDirs.includes("frame-ancestors 'none'"), 'meta CSP must omit frame-ancestors');
    assert.equal(goldenDirs.length, metaDirs.length + 1);
    assert.ok(goldenDirs.includes("frame-ancestors 'none'"));
    assert.deepEqual(
      goldenDirs.filter((d) => d !== "frame-ancestors 'none'"),
      metaDirs,
      'import-reference.headers CSP must equal INERT_REFERENCE_CSP directives',
    );
  });
});

describe('compare', () => {
  it('returns no problems on case-insensitive name match and exact value match', () => {
    const expected = [['X-Frame-Options', 'DENY'], ['X-Content-Type-Options', 'nosniff']];
    const actual = [['x-frame-options', 'DENY'], ['x-content-type-options', 'nosniff']];
    assert.deepEqual(compare(expected, actual, 'test'), []);
  });

  it('reports missing, duplicate, and mismatched header values', () => {
    const expected = [
      ['X-Frame-Options', 'DENY'],
      ['Referrer-Policy', 'strict-origin-when-cross-origin'],
      ['X-Content-Type-Options', 'nosniff'],
    ];
    const actual = [
      ['X-Frame-Options', 'SAMEORIGIN'],
      ['Referrer-Policy', 'strict-origin-when-cross-origin'],
      ['Referrer-Policy', 'strict-origin-when-cross-origin'],
    ];
    const problems = compare(expected, actual, 'live');
    assert.equal(problems.length, 3);
    assert.ok(problems[0].includes('X-Frame-Options differs'));
    assert.ok(problems[0].includes('expected: DENY'));
    assert.ok(problems[0].includes('actual:   SAMEORIGIN'));
    assert.ok(problems[1].includes('live: duplicate Referrer-Policy'));
    assert.ok(problems[2].includes('live: missing X-Content-Type-Options'));
  });
});

describe('opt', () => {
  it('returns default when flag is absent and value when valid', () => {
    assert.equal(opt([], '--url', null), null);
    assert.equal(opt(['--other', '1'], '--headers-file', 'core/public/_headers'), 'core/public/_headers');
    assert.equal(opt(['--url', 'http://127.0.0.1:8787'], '--url', null), 'http://127.0.0.1:8787');
  });

  it('returns undefined when value is missing or starts with "-"', () => {
    assert.equal(opt(['--url'], '--url', null), undefined);
    assert.equal(opt(['--url', '--headers-file', 'x'], '--url', null), undefined);
    assert.equal(opt(['--url', '-v'], '--url', null), undefined);
  });
});

function mockTlsConnect({ protocol = 'TLSv1.3', group = 'X25519MLKEM768' }) {
  return (_opts, onConnect) => {
    const listeners = new Map();
    const sock = {
      getProtocol: () => protocol,
      getEphemeralKeyInfo: () => (group ? { type: 'ECDH', name: group } : null),
      end: () => {},
      destroy: () => {},
      setTimeout: () => {},
      on: (ev, cb) => listeners.set(ev, cb),
    };
    queueMicrotask(onConnect);
    return sock;
  };
}

describe('checkPqcTls', () => {
  it('recognizes X25519MLKEM768 and hybrid ML-KEM groups', () => {
    assert.ok(PQC_GROUPS.includes('X25519MLKEM768'));
    assert.equal(isPqcGroup('X25519MLKEM768'), true);
    assert.equal(isPqcGroup('SecP256r1MLKEM768'), true);
    assert.equal(isPqcGroup('X25519'), false);
    assert.equal(isPqcGroup(null), false);
  });

  it('passes when TLSv1.3 negotiates X25519MLKEM768', async () => {
    const res = await checkPqcTls('https://solo.example', {
      connectFn: mockTlsConnect({ protocol: 'TLSv1.3', group: 'X25519MLKEM768' }),
    });
    assert.equal(res.ok, true);
    assert.equal(res.protocol, 'TLSv1.3');
    assert.equal(res.group, 'X25519MLKEM768');
    assert.deepEqual(res.problems, []);
  });

  it('fails when TLSv1.3 falls back to classical X25519', async () => {
    const res = await checkPqcTls('https://solo.example', {
      connectFn: mockTlsConnect({ protocol: 'TLSv1.3', group: 'X25519' }),
    });
    assert.equal(res.ok, false);
    assert.ok(res.problems.some((p) => p.includes('hybrid PQ key exchange')));
  });

  it('fails when protocol downgrades below TLSv1.3', async () => {
    const res = await checkPqcTls('https://solo.example', {
      connectFn: mockTlsConnect({ protocol: 'TLSv1.2', group: 'X25519MLKEM768' }),
    });
    assert.equal(res.ok, false);
    assert.ok(res.problems.some((p) => p.includes('expected TLSv1.3')));
  });

  it('rejects non-HTTPS URLs', async () => {
    const res = await checkPqcTls('http://127.0.0.1:8787');
    assert.equal(res.ok, false);
    assert.ok(res.problems[0].includes('requires https://'));
  });
});
