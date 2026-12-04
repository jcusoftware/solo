// Pure immutable path, array reorder, and JSON Schema navigation helpers (#76).

/**
 * Read a dotted property path (e.g. "section.title") from an object.
 */
export function getByPath(root, path) {
  if (!root || typeof path !== 'string' || !path) return undefined;
  const parts = path.split('.');
  let cur = root;
  for (const part of parts) {
    if (cur === null || cur === undefined || typeof cur !== 'object') {
      return undefined;
    }
    cur = cur[part];
  }
  return cur;
}

/**
 * Immutably set a dotted property path on `root`, returning `{ rootKey, rootValue, nextRoot }`.
 * Ensures a `SetDataValue` command on `rootKey` carries the complete updated root object.
 */
export function setByPath(root, path, value) {
  const safeRoot = root && typeof root === 'object' ? root : {};
  const parts = String(path || '').split('.').filter(Boolean);
  if (parts.length === 0) {
    throw new Error('invalid_path: path must be non-empty');
  }

  function cloneSet(target, idx) {
    const key = parts[idx];
    const base = target && typeof target === 'object' && !Array.isArray(target) ? { ...target } : {};
    if (idx === parts.length - 1) {
      base[key] = value;
      return base;
    }
    base[key] = cloneSet(base[key], idx + 1);
    return base;
  }

  const nextRoot = cloneSet(safeRoot, 0);
  const rootKey = parts[0];
  return {
    rootKey,
    rootValue: nextRoot[rootKey],
    nextRoot,
  };
}

/**
 * Reorder an item in an array immutably.
 */
export function reorderArray(list, fromIndex, toIndex) {
  if (!Array.isArray(list)) return [];
  if (
    fromIndex < 0 ||
    toIndex < 0 ||
    fromIndex >= list.length ||
    toIndex >= list.length ||
    fromIndex === toIndex
  ) {
    return list.slice();
  }
  const copy = list.slice();
  const [moved] = copy.splice(fromIndex, 1);
  copy.splice(toIndex, 0, moved);
  return copy;
}

/**
 * Walk a JSON Schema `properties` tree by dotted path (e.g. "menu.sections").
 */
export function resolveSchemaAtPath(schema, path) {
  if (!schema || typeof schema !== 'object' || !path) return null;
  const parts = String(path).split('.').filter(Boolean);
  let cur = schema;
  for (const part of parts) {
    if (!cur || typeof cur !== 'object') return null;
    if (cur.properties && cur.properties[part]) {
      cur = cur.properties[part];
    } else if (cur.items && cur.items.properties && cur.items.properties[part]) {
      cur = cur.items.properties[part];
    } else {
      return null;
    }
  }
  return cur;
}

/**
 * Create a clean default value from a JSON Schema node (used by CollectionWidget Add).
 */
export function defaultValueFromSchema(itemSchema) {
  if (!itemSchema || typeof itemSchema !== 'object') return '';
  const type = Array.isArray(itemSchema.type)
    ? itemSchema.type.find((t) => t !== 'null') || 'string'
    : itemSchema.type;

  if (type === 'boolean') return false;
  if (type === 'number' || type === 'integer') return 0;
  if (type === 'array') return [];
  if (type === 'object') {
    const out = {};
    const props = itemSchema.properties || {};
    const required = new Set(Array.isArray(itemSchema.required) ? itemSchema.required : []);
    for (const [key, propSchema] of Object.entries(props)) {
      if (required.has(key) || key === 'name' || key === 'label' || key === 'id') {
        const subType = Array.isArray(propSchema?.type)
          ? propSchema.type.find((t) => t !== 'null')
          : propSchema?.type;
        if (key === 'id') {
          out[key] = `item-${Math.random().toString(36).slice(2, 7)}`;
        } else if (subType === 'array') {
          out[key] = [];
        } else if (subType === 'boolean') {
          out[key] = false;
        } else {
          out[key] = propSchema?.title ? `New ${propSchema.title}` : 'New item';
        }
      }
    }
    return out;
  }
  return itemSchema?.title ? `New ${itemSchema.title}` : 'New entry';
}

export function sanitizeIdSegment(raw) {
  return String(raw || 'field').replace(/[^a-zA-Z0-9_-]+/g, '-');
}
