import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  getByPath,
  setByPath,
  reorderArray,
  resolveSchemaAtPath,
  SchemaForm,
  CollectionWidget,
  ScheduleWidget,
  TokenEditor,
  LayerTree,
  DiagnosticsPanel,
} from '../../packages/@solo-website-system/inspector-kit/src/index.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');

function collectTextAndProps(vnode, out = { buttons: [], text: [] }) {
  if (vnode === null || vnode === undefined || typeof vnode === 'boolean') return out;
  if (typeof vnode === 'string' || typeof vnode === 'number') {
    out.text.push(String(vnode));
    return out;
  }
  if (Array.isArray(vnode)) {
    for (const child of vnode) collectTextAndProps(child, out);
    return out;
  }
  if (typeof vnode === 'object') {
    if (typeof vnode.type === 'function') {
      collectTextAndProps(vnode.type(vnode.props || {}), out);
      return out;
    }
    if (vnode.type === 'button') {
      out.buttons.push(vnode.props || {});
    }
    if (vnode.props && vnode.props.children !== undefined) {
      collectTextAndProps(vnode.props.children, out);
    }
  }
  return out;
}

test('inspector-kit source contains zero pack-specific or hospitality keywords', () => {
  const srcDir = path.join(repoRoot, 'packages/@solo-website-system/inspector-kit/src');
  const banned = /(hospitality|happy_hour|shirlington|va_abc|cocktail|wine|menu_item|venue)/i;
  for (const name of fs.readdirSync(srcDir)) {
    const content = fs.readFileSync(path.join(srcDir, name), 'utf8');
    const match = content.match(banned);
    assert.equal(match, null, `Banned domain term ${match?.[0]} found in inspector-kit/src/${name}`);
  }
});

test('path and reorder helpers manipulate nested objects and arrays immutably', () => {
  const orig = {
    catalog: { title: 'Main', items: [{ name: 'A' }, { name: 'B' }, { name: 'C' }] },
  };
  assert.equal(getByPath(orig, 'catalog.title'), 'Main');
  const { rootKey, rootValue, nextRoot } = setByPath(orig, 'catalog.title', 'Updated');
  assert.equal(rootKey, 'catalog');
  assert.equal(rootValue.title, 'Updated');
  assert.equal(orig.catalog.title, 'Main');
  assert.equal(nextRoot.catalog.title, 'Updated');

  const reordered = reorderArray(orig.catalog.items, 0, 2);
  assert.deepEqual(reordered.map((x) => x.name), ['B', 'C', 'A']);
  assert.deepEqual(orig.catalog.items.map((x) => x.name), ['A', 'B', 'C']);

  const subSchema = resolveSchemaAtPath(
    { properties: { catalog: { type: 'object', properties: { items: { type: 'array' } } } } },
    'catalog.items',
  );
  assert.equal(subSchema?.type, 'array');
});

test('SchemaForm renders arbitrary PackDescriptor and invokes onSetData without domain logic', () => {
  const updates = [];
  const descriptors = [
    {
      id: 'synthetic-pack',
      name: 'Synthetic Catalog Pack',
      version: '0.2.2',
      abi_version: 1,
      schema: {
        type: 'object',
        properties: {
          catalog: {
            type: 'object',
            properties: {
              heading: { type: 'string', title: 'Heading' },
              entries: { type: 'array', items: { type: 'string', title: 'Entry' } },
            },
          },
          hours: { type: 'object' },
        },
      },
      sections: [
        { id: 'main', title: 'Catalog Settings', order: 1 },
        { id: 'sched', title: 'Schedule Settings', order: 2 },
      ],
      ui_hints: [
        {
          path: 'catalog.heading',
          section_id: 'main',
          label: 'Catalog Heading',
          widget: 'text',
          order: 1,
        },
        {
          path: 'catalog.entries',
          section_id: 'main',
          label: 'Entries',
          widget: 'collection',
          add_label: 'Add Entry',
          order: 2,
        },
        {
          path: 'hours',
          section_id: 'sched',
          label: 'Opening Hours',
          widget: 'schedule',
          order: 1,
        },
      ],
    },
  ];
  const tree = SchemaForm({
    descriptors,
    data: {
      catalog: { heading: 'Summer Goods', entries: ['Item 1'] },
      hours: { monday: { opens: '09:00', closes: '17:00', closed: false } },
    },
    diagnostics: [
      {
        plugin_id: 'synthetic-pack',
        rule: 'check-heading',
        severity: 'advisory',
        path: 'catalog.heading',
        message: 'Advisory test note',
        quick_fixes: [],
      },
    ],
    onSetData: (k, v) => updates.push({ k, v }),
  });

  const collected = collectTextAndProps(tree);
  assert.ok(collected.text.includes('Catalog Settings'));
  assert.ok(collected.text.includes('Catalog Heading'));
  assert.ok(collected.text.includes('Advisory test note'));
  assert.ok(collected.text.includes('Monday'));
  assert.ok(collected.buttons.some((b) => typeof b.onClick === 'function'));
  assert.equal(updates.length, 0);
});

test('TokenEditor and DiagnosticsPanel surface Rust contrast results and execute quick fixes', () => {
  const tokenTree = TokenEditor({
    tokens: {
      colors: { bg: '#FAF8F5', text: '#241207' },
      fonts: { body: 'system-ui, sans-serif' },
    },
    contrast: [
      {
        foreground: 'text',
        background: 'bg',
        ratio: 15.23,
        required_ratio: 4.5,
        passes: true,
        usage: 'body',
      },
    ],
  });
  const tokenOut = collectTextAndProps(tokenTree);
  assert.ok(tokenOut.text.some((t) => t.includes('15.23:1') && t.includes('PASS')));

  let appliedFix = null;
  const diagTree = DiagnosticsPanel({
    valid: true,
    pluginDiagnostics: [
      {
        plugin_id: 'demo',
        rule: 'advisory_rule',
        severity: 'advisory',
        path: 'sample.end',
        message: 'Sample advisory warning',
        citation: 'Rule 101',
        quick_fixes: [
          {
            id: 'fix-1',
            title: 'Apply Rust Fix',
            commands: { version: 1, commands: [{ op: 'set_data_value', key: 'sample', value: {} }] },
          },
        ],
      },
    ],
    onApplyQuickFix: (fix) => {
      appliedFix = fix;
    },
  });
  const diagOut = collectTextAndProps(diagTree);
  const fixBtn = diagOut.buttons.find((b) => b['data-fix-id'] === 'fix-1');
  assert.ok(fixBtn);
  fixBtn.onClick();
  assert.equal(appliedFix.id, 'fix-1');

  const layerTree = LayerTree({
    outline: {
      active_page_id: 'home',
      pages: [{ id: 'home', title: 'Home', route: { path: '/' } }],
      nodes: [
        { uid: 'u1', kind: 'element', tag: 'section', label: 'Section 1', children: [] },
        { uid: 'u2', kind: 'element', tag: 'section', label: 'Section 2', children: [] },
      ],
    },
    selectedUid: 'u1',
    onMoveNode: () => {},
  });
  const layerOut = collectTextAndProps(layerTree);
  assert.ok(layerOut.text.includes('Section 1'));
  assert.ok(layerOut.buttons.some((b) => b['aria-label'] === 'Move Section 1 down'));
});
