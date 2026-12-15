// Without a storage grant from the host, every `localStorage` call throws.
// Catch those errors here so the app can keep the list in memory for this
// session.
//
// As on the web, `localStorage` stores strings. Keep JSON encoding, decoding,
// and the type cast here so the rest of the app can work with `Todo`.

const KEY = "todolist.items";

/**
 * @returns {Todo[]}
 */
export function load() {
  try {
    const saved = localStorage.getItem(KEY);
    if (saved === null) return [];
    const items = JSON.parse(saved);
    return Array.isArray(items) ? /** @type {Todo[]} */ (/** @type {unknown} */ (items)) : [];
  } catch (/** @type {any} */ error) {
    console.warn(`todolist: storage unavailable, starting empty (${error.message})`);
    return [];
  }
}

/// Returns whether the write reached disk, so the interface can say so.
/** @param {Todo[]} items */
export function save(items) {
  try {
    localStorage.setItem(KEY, JSON.stringify(items));
    return true;
  } catch (/** @type {any} */ error) {
    console.warn(`todolist: could not save (${error.message})`);
    return false;
  }
}
