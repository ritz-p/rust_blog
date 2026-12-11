document.addEventListener('DOMContentLoaded', async () => {
  const results = document.querySelector('[data-static-listing][data-per]') || document.getElementById('index-results');
  const sidebar = document.querySelector('[data-article-sidebar]');
  const catalog = document.querySelector('[data-taxonomy-index]');
  const notice = document.querySelector('.article-page > .article-deprecated[data-pending-successor]');
  if (!results && !sidebar && !catalog && !notice) return;
  const indexPage = results?.dataset.staticSearch === 'true';
  const dynamic = Date.now() >= Number(document.body.dataset.scheduleAt || Infinity);
  const { pathname, origin } = window.location;
  const base = pathname.replace(/page\/\d+\/$/, '');
  const updatedSort = /^\/(?:tag|category)\/[^/]+\/updated\/$/.test(base);
  const listingBase = base.replace(/archive\/\d{4}\/\d{2}\/$/, '');
  const searchUrl = results?.dataset.searchUrl || '/';
  const allPeriodsUrl = results?.dataset.allPeriodsUrl || listingBase;
  const params = new URLSearchParams(window.location.search);
  const query = (params.get('q') || '').trim();
  const [pathYear, pathMonth] = (results?.dataset.period || '').split('/');
  const year = params.get('year') || results?.dataset.year || pathYear;
  const month = params.get('month') || results?.dataset.month || pathMonth;
  const validPeriod = /^\d{4}$/.test(year) && Number(month) >= 1 && Number(month) <= 12;
  const periodPath = validPeriod ? `/archive/${year}/${String(Number(month)).padStart(2, '0')}/` : allPeriodsUrl;
  if (!dynamic && !query) {
    if (!indexPage) return;
    if (validPeriod && (window.location.pathname === '/' || window.location.pathname === searchUrl)) window.location.replace(periodPath);
    return;
  }
  if (!dynamic && !indexPage) return;
  const searching = indexPage && Boolean(query);
  const input = document.getElementById('search-query');
  const status = document.getElementById('search-status');
  const form = document.getElementById('article-search');
  if (searching) {
    input.value = query;
    document.getElementById('clear-search').href = dynamic && validPeriod ? allPeriodsUrl + '?' + new URLSearchParams({year, month}) : periodPath;
  }
  const per = Math.max(1, (searching ? Number.parseInt(params.get('per'), 10) : 0) || Number(results?.dataset.per) || 10);
  if (searching) {
    form.elements.per.value = String(per);
    for (const [name, value] of [['year', year], ['month', month]]) {
      if (!value) continue;
      let field = form.elements[name];
      if (!field) {
        field = document.createElement('input');
        field.type = 'hidden';
        field.name = name;
        form.append(field);
      }
      field.value = value;
    }
    for (const option of document.querySelectorAll('[data-period-filter] option')) {
      option.selected = option.dataset.href === periodPath;
    }
    status.textContent = '検索中…';
  }

  function element(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function fragments(text, terms, excerpt) {
    const chars = Array.from(text || '');
    const folded = (text || '').toLowerCase();
    const origins = [];
    // Contextual default casing (Σ → ς/σ) preserves UTF-16 lengths, so
    // per-character lengths can map whole-string lowercase back to its source.
    chars.forEach((ch, index) => {
      const lower = ch.toLowerCase();
      origins.push(...Array(lower.length).fill(index));
    });
    const matches = Array(chars.length).fill(false);
    for (const term of terms) {
      let offset = 0;
      while ((offset = folded.indexOf(term, offset)) !== -1) {
        matches.fill(true, origins[offset], origins[offset + term.length - 1] + 1);
        offset += term.length;
      }
    }
    const start = excerpt ? Math.max(0, matches.indexOf(true) - 40) : 0;
    const end = excerpt ? Math.min(chars.length, start + 160) : chars.length;
    const parts = start ? [{ text: '…', matched: false }] : [];
    for (let i = start; i < end; i++) {
      if (parts.length && parts.at(-1).matched === matches[i]) parts.at(-1).text += chars[i];
      else parts.push({ text: chars[i], matched: matches[i] });
    }
    if (end < chars.length) parts.push({ text: '…', matched: false });
    return parts;
  }

  function appendFragments(node, parts) {
    for (const part of parts) {
      node.append(part.matched ? element('mark', '', part.text) : document.createTextNode(part.text));
    }
  }

  function pageUrl(page) {
    const url = new URL(searching ? searchUrl : base, origin);
    if (searching) {
      url.searchParams.set('q', query);
      url.searchParams.set('per', String(per));
    }
    if (page > 1 || searching) url.searchParams.set('page', String(page));
    if (year) url.searchParams.set('year', year);
    if (month) url.searchParams.set('month', month);
    return url.pathname + url.search;
  }

  function link(text, page, className, disabled = false, current = false) {
    const node = element(disabled || current ? 'span' : 'a', className, text);
    if (disabled) node.setAttribute('aria-disabled', 'true');
    if (current) node.setAttribute('aria-current', 'page');
    if (!disabled && !current) node.href = pageUrl(page);
    return node;
  }

  try {
    const response = await fetch('/search-index.json', { cache: 'no-cache' });
    if (!response.ok) throw new Error('search index unavailable');
    const records = await response.json();
    const now = Date.now();
    const articles = records.filter(article => article.published_at === undefined || article.published_at <= now);
    if (notice) {
      const successor = articles.find(article => article.url === notice.dataset.pendingSuccessor);
      if (successor) {
        const link = element('a', '', successor.title);
        link.href = successor.url;
        notice.append('。後継記事「', link, '」をご覧ください。');
        delete notice.dataset.pendingSuccessor;
      }
    }
    if (sidebar) {
      const index = articles.findIndex(article => article.url === pathname);
      const groups = [['最新記事', articles.slice(0, 5)]];
      if (index !== -1) groups.push(['前後の記事', articles.slice(Math.max(0, index - 3), index + 4).filter(article => article.url !== pathname)]);
      const menus = groups.filter(([, items]) => items.length).map(([label, items]) => {
        const menu = element('aside', 'menu mt-5');
        menu.setAttribute('aria-label', label);
        const list = element('ul', 'menu-list');
        for (const item of items) {
          const li = element('li');
          const anchor = element('a', '', item.title);
          anchor.href = item.url;
          li.append(anchor);
          list.append(li);
        }
        menu.append(element('p', 'menu-label', label), list);
        return menu;
      });
      const adjacent = document.querySelector('.article-adjacent');
      if (adjacent && index >= 0) {
        adjacent.replaceChildren();
        for (const [label, item] of [['前の記事', articles[index + 1]], ['次の記事', articles[index - 1]]]) {
          if (!item) continue;
          const link = element('a');
          link.href = item.url;
          link.append(element('small', '', label), item.title);
          adjacent.append(link);
        }
      }
      sidebar.replaceChildren(...menus);
    }
    if (catalog) {
      const kind = catalog.dataset.taxonomyIndex;
      const entries = new Map(articles.flatMap(article => (article[kind] || []).map(term => [term.url, term])));
      if (entries.size || catalog.querySelector('a[href^="/tag/"], a[href^="/category/"]')) {
        const list = element('ul', 'content');
        for (const term of [...entries.values()].sort((a, b) => a.name.localeCompare(b.name))) {
          const li = element('li', 'mb-3');
          const anchor = element('a', 'tag is-light is-medium', (kind === 'tags' ? '#' : '') + term.name);
          anchor.href = term.url;
          li.append(anchor);
          list.append(li);
        }
        catalog.replaceChildren(list);
      }
    }
    if (!results) return;
    const section = results.dataset.section;
    const taxonomy = results.dataset.taxonomy;
    const recent = results.hasAttribute("data-updated-list");
    const scope = articles.filter(article =>
      (!recent || article.was_updated) &&
      (!section || section === 'all' || article.section === section) &&
      (!taxonomy || article[taxonomy === 'tag' ? 'tags' : 'categories']?.some(term => decodeURI(term.url) === decodeURI(updatedSort ? base.slice(0, -'updated/'.length) : base)))
    );
    const filter = document.querySelector('[data-period-filter]');
    if (filter && dynamic) {
      for (const option of [...filter.options].slice(1)) option.remove();
      const periods = new Set(scope.map(article => `${article.year}/${String(article.month).padStart(2, '0')}`));
      for (const period of periods) {
        const [year, month] = period.split('/');
        const option = element('option', '', period);
        const periodQuery = new URLSearchParams({year, month});
        option.dataset.href = allPeriodsUrl + '?' + periodQuery;
        if (indexPage) option.dataset.searchHref = searchUrl + '?' + periodQuery;
        option.selected = validPeriod && year === String(Number(params.get('year') || results.dataset.year || pathYear)) &&
          Number(month) === Number(params.get('month') || results.dataset.month || pathMonth);
        filter.append(option);
      }
      filter.closest('[data-period-control]').hidden = !periods.size;
      if (form) {
        for (const [name, value] of [['year', year], ['month', month]]) {
          if (!value || !validPeriod) continue;
          let field = form.elements[name];
          if (!field) {
            field = element('input');
            field.type = 'hidden';
            field.name = name;
            form.append(field);
          }
          field.value = value;
        }
        document.getElementById('clear-search').href = validPeriod ? allPeriodsUrl + '?' + new URLSearchParams({year, month}) : allPeriodsUrl;
      }
    }
    const terms = searching ? query.toLowerCase().split(/\s+/u).filter(Boolean) : [];
    const matches = scope.filter(article =>
      terms.every(term => article.text.includes(term)) &&
      (!(year || month) || (validPeriod && article.year === Number(year) && article.month === Number(month)))
    );
    if (recent || (taxonomy && updatedSort)) matches.sort((a, b) => b.updated_at_ms - a.updated_at_ms);
    const totalPages = Math.max(1, Math.ceil(matches.length / per));
    const page = Math.min(totalPages, Math.max(1, Number.parseInt(params.get('page'), 10) || Number(pathname.match(/page\/(\d+)\/$/)?.[1]) || 1));
    if (searching) status.textContent = `「${query}」の検索結果: ${matches.length}件`;
    results.replaceChildren();
    if (!matches.length) {
      results.append(element('p', 'has-text-grey', searching ? '一致する記事がありません。' : 'まだ記事がありません。'));
      return;
    }
    const list = element('div', 'article-list');
    for (const article of matches.slice((page - 1) * per, page * per)) {
      const cardUrl = section === 'all' ? article.url + '?from=all' : article.url;
      const card = element('article', 'article-card');
      if (article.icatch_path) {
        const imageUrl = new URL(article.icatch_path, window.location.origin);
        if (['http:', 'https:'].includes(imageUrl.protocol)) {
          const imageLink = element('a', 'article-card-image');
          imageLink.href = cardUrl;
          imageLink.tabIndex = -1;
          imageLink.setAttribute('aria-hidden', 'true');
          const image = element('img');
          Object.assign(image, { src: imageUrl.href, alt: '', loading: 'lazy', decoding: 'async', width: 240, height: 160 });
          imageLink.append(image);
          card.append(imageLink);
        }
      }
      const body = element('div', 'article-card-body');
      const date = element('p', 'article-card-date');
      for (const [stamp, label] of [[article.created_at, '公開日'], [article.updated_at, '更新日']]) {
        if (!stamp || (label === '更新日' && !recent && stamp.slice(0, 10) === article.created_at.slice(0, 10))) continue;
        const time = element('time', '', stamp.slice(0, 10).replaceAll('-', '/'));
        time.dateTime = stamp;
        const item = element('span', 'date-item', label === '更新日' ? ' / 更新日 ' : '公開日 ');
        item.append(time);
        date.append(item);
      }
      const title = element('h2', 'article-card-title');
      const titleLink = element('a');
      appendFragments(titleLink, fragments(article.title, terms, false));
      titleLink.href = cardUrl;
      title.append(titleLink);
      body.append(date, title);
      const bodyParts = searching ? fragments(article.body, terms, true) : [];
      const parts = searching && bodyParts.some(part => part.matched) ? bodyParts : fragments(article.excerpt, terms, true);
      if (parts.length) {
        const excerpt = element('p', 'article-card-excerpt');
        appendFragments(excerpt, parts);
        body.append(excerpt);
      }
      card.append(body);
      list.append(card);
    }
    results.append(list);
    const nav = element('nav', 'pagination is-centered');
    nav.setAttribute('aria-label', 'pagination');
    nav.append(link('Prev', page - 1, 'pagination-previous', page === 1));
    nav.append(link('Next', page + 1, 'pagination-next', page === totalPages));
    const pages = element('ul', 'pagination-list');
    function addPage(node) {
      const item = element('li');
      item.append(node);
      pages.append(item);
    }
    addPage(link('Latest', 1, 'pagination-link', page === 1));
    for (let number = Math.max(1, page - 3); number <= Math.min(totalPages, page + 3); number++) {
      addPage(link(String(number), number, `pagination-link${number === page ? ' is-current' : ''}`, false, number === page));
    }
    addPage(link('Oldest', totalPages, 'pagination-link', page === totalPages));
    nav.append(pages);
    results.append(nav, element('p', 'has-text-centered', `Page ${page} / ${totalPages}`));
  } catch (error) {
    if (searching) status.textContent = '検索データを読み込めませんでした。ページを再読み込みしてください。';
  }
});
