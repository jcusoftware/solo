// Accessible page switcher and hierarchical layer tree (#76).
import { h } from 'preact';

function flattenVisibleNodes(nodes, pageId, parentUid = null, depth = 0, out = []) {
  const list = Array.isArray(nodes) ? nodes : [];
  list.forEach((node, index) => {
    out.push({
      node,
      pageId,
      parentUid,
      index,
      siblingCount: list.length,
      depth,
    });
    if (Array.isArray(node.children) && node.children.length > 0) {
      flattenVisibleNodes(node.children, pageId, node.uid, depth + 1, out);
    }
  });
  return out;
}

export function LayerTree({
  outline = null,
  selectedUid = null,
  onSelectPage,
  onSelectNode,
  onMoveNode,
}) {
  const pages = outline?.pages || [];
  const activePageId = outline?.active_page_id || pages[0]?.id || '';
  const flatNodes = flattenVisibleNodes(outline?.nodes || [], activePageId);

  function handleTreeKeyDown(e, flatIndex) {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      const next = flatNodes[Math.min(flatNodes.length - 1, flatIndex + 1)];
      if (next) onSelectNode?.(next.node.uid);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      const prev = flatNodes[Math.max(0, flatIndex - 1)];
      if (prev) onSelectNode?.(prev.node.uid);
    }
  }

  return h(
    'div',
    { class: 'sws-layer-tree' },
    h(
      'div',
      { class: 'sws-tree-section' },
      h('p', { class: 'sws-label' }, 'Pages'),
      h(
        'ul',
        { class: 'sws-page-list', role: 'list' },
        pages.map((p) => {
          const active = p.id === activePageId;
          const routeText =
            p.route?.path || (p.route?.pattern ? p.route.pattern : '/');
          return h(
            'li',
            { key: p.id },
            h(
              'button',
              {
                type: 'button',
                class: active ? 'sws-page-btn sws-page-btn-active' : 'sws-page-btn',
                'aria-current': active ? 'page' : undefined,
                onClick: () => onSelectPage?.(p.id),
              },
              `${p.title || p.id} (${routeText})`,
            ),
          );
        }),
      ),
    ),
    h(
      'div',
      { class: 'sws-tree-section' },
      h('p', { class: 'sws-label', id: 'sws-layers-heading' }, 'Document layers'),
      h(
        'ul',
        {
          class: 'sws-node-list',
          role: 'tree',
          'aria-labelledby': 'sws-layers-heading',
        },
        flatNodes.map((entry, idx) => {
          const { node, parentUid, index, siblingCount, depth } = entry;
          const isSelected = node.uid === selectedUid;
          const canMove = Boolean(onMoveNode) && siblingCount > 1;
          return h(
            'li',
            {
              key: node.uid,
              role: 'treeitem',
              'aria-selected': isSelected ? 'true' : 'false',
              'aria-level': depth + 1,
              class: isSelected ? 'sws-node-row sws-node-selected' : 'sws-node-row',
              style: `padding-left: ${Math.min(depth, 5) * 12 + 6}px`,
            },
            h(
              'button',
              {
                type: 'button',
                class: 'sws-node-select-btn',
                onClick: () => onSelectNode?.(node.uid),
                onKeyDown: (e) => handleTreeKeyDown(e, idx),
              },
              node.label || node.tag || node.kind,
            ),
            canMove
              ? h(
                  'div',
                  { class: 'sws-btn-group' },
                  h(
                    'button',
                    {
                      type: 'button',
                      class: 'sws-btn sws-btn-icon',
                      disabled: index === 0,
                      'aria-label': `Move ${node.label || node.uid} up`,
                      onClick: () =>
                        onMoveNode({
                          uid: node.uid,
                          pageId: activePageId,
                          parentUid,
                          fromIndex: index,
                          toIndex: index - 1,
                        }),
                    },
                    'Up',
                  ),
                  h(
                    'button',
                    {
                      type: 'button',
                      class: 'sws-btn sws-btn-icon',
                      disabled: index === siblingCount - 1,
                      'aria-label': `Move ${node.label || node.uid} down`,
                      onClick: () =>
                        onMoveNode({
                          uid: node.uid,
                          pageId: activePageId,
                          parentUid,
                          fromIndex: index,
                          toIndex: index + 1,
                        }),
                    },
                    'Down',
                  ),
                )
              : null,
          );
        }),
      ),
    ),
  );
}
