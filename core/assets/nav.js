let selectedTheme = 'system';
try {
  const stored = window.localStorage.getItem('theme');
  if (stored === 'light' || stored === 'dark') selectedTheme = stored;
} catch { /* Storage is optional. */ }
document.documentElement.dataset.theme = selectedTheme;

function highlightLines(code) {
  const ranges = code.dataset.lines.split(',').flatMap(part => {
    const match = /^([1-9]\d*)(?:-([1-9]\d*))?$/.exec(part);
    if (!match) return [];
    return [[Number(match[1]), Number(match[2] || match[1])]];
  });
  const walker = document.createTreeWalker(code, 4);
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  let line = 1;
  for (const node of nodes) {
    const fragment = document.createDocumentFragment();
    for (const part of node.data.split(/(\n)/)) {
      if (part === '\n') line++;
      if (part && part !== '\n' && ranges.some(([start, end]) => line >= start && line <= end)) {
        const mark = document.createElement('span');
        mark.className = 'code-highlight';
        mark.textContent = part;
        fragment.append(mark);
      } else {
        fragment.append(part);
      }
    }
    node.replaceWith(fragment);
  }
}

document.addEventListener('DOMContentLoaded', () => {
  const references = document.querySelector('[data-backlinks]');
  if (references) {
    for (const item of references.querySelectorAll('li[data-time]')) item.hidden = Number(item.dataset.time) > Date.now();
    references.hidden = !references.querySelector('li:not([hidden])');
  }
  const series = document.querySelector('[data-series-order]');
  if (series) {
    const order = Number(series.dataset.seriesOrder);
    let prev, next;
    for (const part of series.querySelectorAll('li[data-time]')) {
      part.hidden = Number(part.dataset.time) > Date.now();
      if (part.hidden) continue;
      if (part.value < order) prev = part.firstElementChild;
      if (part.value > order && !next) next = part.firstElementChild;
    }
    const links = series.querySelector('[data-series-links]');
    links.replaceChildren();
    for (const [label, part] of [['前の回', prev], ['次の回', next]]) {
      if (!part) continue;
      const link = document.createElement('a');
      link.href = part.href;
      link.textContent = label + '：' + part.textContent;
      links.append(link, ' ');
    }
  }
  const theme = document.getElementById('theme-choice');
  if (theme) {
    theme.value = selectedTheme;
    theme.addEventListener('change', () => {
      document.documentElement.dataset.theme = theme.value;
      try { window.localStorage.setItem('theme', theme.value); } catch { /* Storage is optional. */ }
    });
  }
  const ageNotice = document.querySelector('[data-age-at]');
  if (ageNotice) ageNotice.hidden = Date.now() < Number(ageNotice.dataset.ageAt);

  const back = document.querySelector('[data-return-listing]');
  if (back && new URLSearchParams(window.location.search).get('from') === 'all') {
    const all = document.querySelector('.article-tabs a[href="/all"], .article-tabs a[href="/all/"]');
    if (all) {
      back.href = all.href;
      back.textContent = '← ' + all.textContent + 'の一覧へ';
    }
  }
  if (window.matchMedia?.('(max-width: 768px)').matches) {
    for (const toc of document.querySelectorAll('.table-of-contents details')) {
      if (toc.querySelectorAll('li').length > 6) toc.open = false;
    }
  }
  for (const image of document.querySelectorAll('.article-page .content img[src]')) {
    if (image.closest('a') || !/^https?:/i.test(image.src)) continue;
    const link = document.createElement('a');
    link.href = image.src;
    link.setAttribute('aria-label', (image.alt || '画像') + 'を原寸で開く');
    image.before(link);
    link.append(image);
  }
  for (const code of document.querySelectorAll('.content pre > code')) {
    if (code.dataset.mermaid) {
      const diagram = document.createElement('div');
      diagram.className = 'mermaid-diagram';
      diagram.tabIndex = 0;
      const image = document.createElement('img');
      image.alt = 'Mermaid 図（ソースは以下に表示）';
      image.src = 'data:image/svg+xml;base64,' + code.dataset.mermaid;
      diagram.append(image);
      code.parentElement.before(diagram);
    }
    const toolbar = document.createElement('div');
    toolbar.className = 'code-toolbar';
    const label = document.createElement('span');
    label.textContent = [code.dataset.language || 'Text', code.dataset.filename].filter(Boolean).join(' · ');
    if (code.dataset.lines) highlightLines(code);
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'button is-small';
    button.setAttribute('aria-label', 'コードをコピー');
    button.innerHTML = '<svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="8" y="8" width="12" height="13" rx="2"/><path d="M16 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h3"/></svg>';
    const status = document.createElement('span');
    status.setAttribute('role', 'status');
    button.addEventListener('click', async () => {
      try {
        await window.navigator.clipboard.writeText(code.textContent);
        status.textContent = '';
      } catch {
        const range = document.createRange();
        range.selectNodeContents(code);
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        status.textContent = 'コピーできません。選択したコードを手動でコピーしてください。';
      }
    });
    toolbar.append(label, button, status);
    code.parentElement.before(toolbar);
  }
  for (const scroller of document.querySelectorAll('.content table, .content pre')) {
    const frame = document.createElement('div');
    frame.className = 'scroll-frame';
    scroller.before(frame);
    frame.append(scroller);
    const update = () => {
      const remaining = scroller.scrollWidth - scroller.clientWidth;
      frame.classList.toggle('more-left', scroller.scrollLeft > 1);
      frame.classList.toggle('more-right', remaining - scroller.scrollLeft > 1);
      if (remaining > 1) scroller.tabIndex = 0;
      else scroller.removeAttribute('tabindex');
    };
    scroller.addEventListener('scroll', update, { passive: true });
    if (window.ResizeObserver) new window.ResizeObserver(update).observe(scroller);
    window.addEventListener('load', update, { once: true });
    update();
  }
  const focusLegacyHeading = () => {
    let id;
    try {
      id = decodeURIComponent(window.location.hash.slice(1));
    } catch {
      return;
    }
    if (!/^toc-heading-\d+$/.test(id)) return;
    const anchor = document.getElementById(id);
    const heading = anchor?.nextElementSibling;
    if (anchor?.tagName !== 'SPAN' || !/^H[1-6]$/.test(heading?.tagName || '')) return;
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
    heading.scrollIntoView({ block: 'start' });
  };
  window.addEventListener('hashchange', focusLegacyHeading);
  focusLegacyHeading();
  for (const heading of document.querySelectorAll('.content :is(h1,h2,h3,h4,h5,h6)[id^="heading-"]')) {
    const link = document.createElement('a');
    link.href = `#${heading.id}`;
    link.textContent = ' #';
    link.setAttribute('aria-label', '見出しへのリンク');
    heading.append(link);
  }
  const source = document.querySelector('dialog.markdown-source');
  const showSource = document.querySelector('[data-show-markdown]');
  if (source && showSource && typeof source.showModal === 'function') {
    const code = source.querySelector('code');
    const status = source.querySelector('[role="status"]');
    let scrollY;
    showSource.hidden = false;
    showSource.addEventListener('click', () => {
      scrollY = window.scrollY;
      code.textContent = JSON.parse(source.dataset.source);
      status.textContent = '';
      source.showModal();
    });
    source.addEventListener('close', () => {
      showSource.focus({ preventScroll: true });
      window.scrollTo({ top: scrollY, behavior: 'instant' });
    });
    source.querySelector('[data-copy-markdown]').addEventListener('click', async () => {
      try {
        await window.navigator.clipboard.writeText(code.textContent);
        status.textContent = 'コピーしました。';
      } catch {
        const range = document.createRange();
        range.selectNodeContents(code);
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        status.textContent = '選択した本文を手動でコピーしてください。';
      }
    });
  }

  const burgers = Array.prototype.slice.call(document.querySelectorAll('.navbar-burger'), 0);
  burgers.forEach((el) => {
    el.addEventListener('click', () => {
      const target = el.dataset.target;
      const targetElement = document.getElementById(target);
      if (targetElement) {
        const expanded = targetElement.classList.toggle('is-active');
        el.classList.toggle('is-active', expanded);
        el.setAttribute('aria-expanded', String(expanded));
      }
    });
  });

  const periodFilter = document.querySelector('[data-period-filter]');
  if (periodFilter) {
    periodFilter.addEventListener('change', (event) => {
      const select = event.currentTarget;
      const option = select.options[select.selectedIndex];
      const query = (new URLSearchParams(window.location.search).get('q') || '').trim();
      const href = option ? ((query && option.dataset.searchHref) || option.dataset.href) : '';
      if (href) {
        const url = new URL(href, window.location.origin);
        if (query) url.searchParams.set('q', query);
        window.location.assign(url.href);
      }
    });
  }
});
