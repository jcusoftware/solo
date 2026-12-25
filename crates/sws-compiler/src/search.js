(function () {
  const form = document.querySelector('#sws-search-form');
  const input = document.querySelector('#sws-search-input');
  const status = document.querySelector('#sws-search-status');
  const resultsList = document.querySelector('#sws-search-results');
  if (!form || !input || !status || !resultsList) return;

  const indexUrl = form.getAttribute('data-index-url') || '/search-index.json';
  let cachedIndex = null;

  async function loadIndex() {
    if (cachedIndex) return cachedIndex;
    const resp = await fetch(indexUrl);
    if (!resp.ok) throw new Error('Search index unavailable');
    const data = await resp.json();
    cachedIndex = Array.isArray(data && data.entries) ? data.entries : [];
    return cachedIndex;
  }

  function tokenize(q) {
    return q
      .toLowerCase()
      .trim()
      .split(/\s+/)
      .filter(Boolean);
  }

  function scoreEntry(entry, terms) {
    const title = (entry.title || '').toLowerCase();
    const summary = (entry.summary || '').toLowerCase();
    const tags = Array.isArray(entry.tags) ? entry.tags.join(' ').toLowerCase() : '';
    const text = (entry.text || '').toLowerCase();

    let total = 0;
    for (const term of terms) {
      let s = 0;
      if (title.includes(term)) s += 5;
      if (tags.includes(term)) s += 3;
      if (summary.includes(term)) s += 2;
      if (text.includes(term)) s += 1;
      if (s === 0) return 0;
      total += s;
    }
    return total;
  }

  function renderResults(query, entries) {
    const terms = tokenize(query);
    if (!terms.length) {
      resultsList.replaceChildren();
      status.textContent = '';
      return;
    }

    const matches = entries
      .map((entry) => ({ entry, score: scoreEntry(entry, terms) }))
      .filter((m) => m.score > 0)
      .sort((a, b) => b.score - a.score || (a.entry.url || '').localeCompare(b.entry.url || ''));

    const frag = document.createDocumentFragment();
    for (const { entry } of matches) {
      const li = document.createElement('li');
      const h = document.createElement('h2');
      const a = document.createElement('a');
      a.href = entry.url || '/';
      a.textContent = entry.title || entry.url || 'Untitled';
      h.append(a);
      li.append(h);
      const snippet = entry.summary || entry.text || '';
      if (snippet) {
        const p = document.createElement('p');
        p.textContent = snippet;
        li.append(p);
      }
      frag.append(li);
    }
    resultsList.replaceChildren(frag);
    status.textContent =
      matches.length === 1
        ? `1 result for "${query.trim()}".`
        : `${matches.length} results for "${query.trim()}".`;
  }

  async function runSearch(query, updateUrl) {
    const trimmed = query.trim();
    if (updateUrl && typeof history.replaceState === 'function') {
      const u = new URL(window.location.href);
      if (trimmed) u.searchParams.set('q', trimmed);
      else u.searchParams.delete('q');
      history.replaceState(null, '', u.toString());
    }
    if (!trimmed) {
      renderResults('', []);
      return;
    }
    status.textContent = 'Searching…';
    try {
      const entries = await loadIndex();
      renderResults(trimmed, entries);
    } catch {
      status.textContent = 'Search index could not be loaded.';
    }
  }

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    runSearch(input.value, true);
  });

  const initialQ = new URLSearchParams(window.location.search).get('q') || '';
  if (initialQ) {
    input.value = initialQ;
    runSearch(initialQ, false);
  }
})();
