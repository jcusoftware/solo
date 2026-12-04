// Parent-owned selection overlay synchronized to canvas-bridge geometry
// notifications without injecting editor chrome into the sandboxed iframe (#77).
import { h } from 'preact';

export function SelectionOverlay({
  geometry = null,
  selection = null,
  onMoveUp = null,
  onMoveDown = null,
  onClear = null,
}) {
  if (!geometry || !geometry.found || !geometry.rect || !selection?.node) {
    return null;
  }

  const { rect } = geometry;
  const node = selection.node;
  const label = node.tag ? `<${node.tag}>` : node.kind || 'node';
  const canMove = node.container && node.sibling_count > 1;

  return h(
    'div',
    {
      class: 'sws-selection-overlay',
      'aria-label': `Selected element ${label}`,
      style: {
        left: `${Math.max(0, rect.x)}px`,
        top: `${Math.max(0, rect.y)}px`,
        width: `${Math.max(8, rect.width)}px`,
        height: `${Math.max(8, rect.height)}px`,
      },
    },
    h(
      'div',
      {
        class: 'sws-selection-toolbar',
        style: {
          top: rect.y < 38 ? '2px' : '-34px',
        },
      },
      h('span', { class: 'sws-selection-chip' }, `${label}${node.id ? `#${node.id}` : ''}`),
      canMove
        ? h(
            'button',
            {
              type: 'button',
              class: 'sws-btn sws-btn-icon',
              disabled: node.index <= 0,
              'aria-label': `Move selected ${label} up`,
              onClick: () => onMoveUp?.(node),
            },
            'Up',
          )
        : null,
      canMove
        ? h(
            'button',
            {
              type: 'button',
              class: 'sws-btn sws-btn-icon',
              disabled: node.index >= node.sibling_count - 1,
              'aria-label': `Move selected ${label} down`,
              onClick: () => onMoveDown?.(node),
            },
            'Down',
          )
        : null,
      h(
        'button',
        {
          type: 'button',
          class: 'sws-btn sws-btn-icon',
          'aria-label': 'Clear element selection',
          onClick: () => onClear?.(),
        },
        'Deselect',
      ),
    ),
  );
}
