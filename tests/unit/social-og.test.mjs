import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const SOCIAL_RS = resolve(ROOT, 'crates/sws-compiler/src/social.rs');

describe('social links & OG share card generator (#126)', () => {
  it('enforces accessible target sizes, focus-visible, and rel=noopener noreferrer', () => {
    const src = readFileSync(SOCIAL_RS, 'utf8');
    assert.match(src, /min-width:\s*24px;/);
    assert.match(src, /min-height:\s*24px;/);
    assert.match(src, /:focus-visible/);
    assert.match(src, /aria-label=\\"Social links\\"/);
    assert.match(src, /rel=\\"noopener noreferrer\\"/);
    assert.match(src, /aria-hidden=\\"true\\"/);
  });

  it('generates deterministic 1200x630 SVG share cards with XML escaping and zero scripts', () => {
    const src = readFileSync(SOCIAL_RS, 'utf8');
    assert.match(src, /viewBox=\\"0 0 1200 630\\"/);
    assert.match(src, /width=\\"1200\\" height=\\"630\\"/);
    assert.match(src, /esc_html/);
    const svgFn = src.slice(src.indexOf('pub fn render_og_card_svg'), src.indexOf('#[cfg(test)]'));
    assert.doesNotMatch(svgFn, /<script/i);
  });

  it('uses og/<page-id>.svg relative path', () => {
    const src = readFileSync(SOCIAL_RS, 'utf8');
    assert.match(src, /og\/\{slug\}\.svg/);
  });
});
