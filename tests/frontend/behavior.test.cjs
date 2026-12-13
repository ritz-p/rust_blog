const assert = require('node:assert/strict');
const { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const { test } = require('node:test');
const { JSDOM } = require('jsdom');

const fixture = `<!doctype html><html><body>
  <button class="navbar-burger" data-target="menu"></button><div id="menu"></div>
  <div data-period-control><select data-period-filter><option data-href="/">All</option>
    <option data-href="/archive/2026/09/">September</option></select></div>
  <form id="article-search"><input id="search-query"><input name="per"></form>
  <a id="clear-search"></a><p id="search-status"></p>
  <div id="index-results" data-static-search="true" data-per="2"></div>
</body></html>`;

async function browser(t, script, query = '', fetch = undefined, html = fixture, now = Date.now()) {
  const dom = new JSDOM(html, { url: `https://blog.example/${query}` });
  t.after(() => dom.window.close());
  await new Promise(resolve => dom.window.document.addEventListener('DOMContentLoaded', resolve, { once: true }));
  let handler;
  const document = dom.window.document;
  const addEventListener = document.addEventListener.bind(document);
  document.addEventListener = (event, callback, options) => {
    if (event === 'DOMContentLoaded') handler = callback;
    else addEventListener(event, callback, options);
  };
  const navigations = [];
  const location = {
    origin: dom.window.location.origin,
    pathname: dom.window.location.pathname, search: dom.window.location.search, hash: dom.window.location.hash,
    assign: href => navigations.push(href), replace: href => navigations.push(href),
  };
  for (const name of [script].flat()) {
    const source = readFileSync(path.resolve(__dirname, '../../core/assets', name), 'utf8');
    vm.runInNewContext(source, { document, window: { location, addEventListener: dom.window.addEventListener.bind(dom.window) }, URL, URLSearchParams, fetch, Date: { now: () => now } });
    await handler();
  }
  return { document, navigations };
}

test('menu toggles and month navigation preserves the search query', async t => {
  const { document, navigations } = await browser(t, 'nav.js', '?q=%20Rust%20日本語%20');
  const button = document.querySelector('.navbar-burger');
  button.click();
  assert.ok(button.classList.contains('is-active'));
  assert.equal(button.getAttribute('aria-expanded'), 'true');
  assert.ok(document.getElementById('menu').classList.contains('is-active'));
  button.click();
  assert.ok(!document.getElementById('menu').classList.contains('is-active'));
  assert.equal(button.getAttribute('aria-expanded'), 'false');
  const select = document.querySelector('select');
  select.selectedIndex = 1;
  select.dispatchEvent(new document.defaultView.Event('change'));
  const url = new URL(navigations[0]);
  assert.equal(url.pathname, '/archive/2026/09/');
  assert.equal(url.searchParams.get('q'), 'Rust 日本語');
});

const articles = Array.from({ length: 5 }, (_, index) => ({
  title: `<img src=x onerror=alert(1)> Rust ${index}`,
  text: `rust 日本語 ${index}`, url: `/posts/${index}/`, excerpt: '<b>plain text</b>',
  year: 2026, month: 9, created_at: '2026-09-01', updated_at: '2026-09-01',
}));

test('search combines terms, paginates, preserves period and renders text safely', async t => {
  const { document } = await browser(t, 'search.js', '?q=RUST+日本語&page=2&year=2026&month=9', async (url, options) => {
    assert.equal(url, '/search-index.json');
    assert.equal(options.cache, 'no-cache');
    return { ok: true, json: async () => [...articles, { ...articles[0], month: 8 }, { ...articles[0], text: 'rust only' }] };
  });
  assert.equal(document.querySelectorAll('.article-card').length, 2);
  assert.match(document.getElementById('search-status').textContent, /5件/);
  assert.match(document.querySelector('.article-card-title').textContent, /Rust 2$/);
  assert.equal(document.querySelectorAll('.article-card img, .article-card b').length, 0);
  const next = new URL(document.querySelector('.pagination-next').href);
  assert.equal(next.searchParams.get('q'), 'RUST 日本語');
  assert.equal(next.searchParams.get('page'), '3');
  assert.equal(next.searchParams.get('month'), '9');
  assert.equal(document.getElementById('clear-search').pathname, '/archive/2026/09/');
  assert.equal(document.querySelector('nav.pagination').nextElementSibling.textContent, 'Page 2 / 3');
});

test('empty results and fetch failures produce visible status messages', async t => {
  const empty = await browser(t, 'search.js', '?q=missing', async () => ({ ok: true, json: async () => articles }));
  assert.match(empty.document.getElementById('index-results').textContent, /一致する記事がありません/);
  const failed = await browser(t, 'search.js', '?q=rust', async () => ({ ok: false }));
  assert.match(failed.document.getElementById('search-status').textContent, /読み込めません/);
});

test('search highlights late body matches and keeps HTML and Unicode as text', async t => {
  const body = `${'前文'.repeat(150)} 東京 <img src=x> 😀`;
  const article = { ...articles[0], body, text: `rust ${body.toLowerCase()}`, excerpt: 'unrelated excerpt' };
  const { document } = await browser(t, 'search.js', '?q=RUST+東京', async () => ({ ok: true, json: async () => [article] }));
  const excerpt = document.querySelector('.article-card-excerpt');
  assert.equal(excerpt.querySelector('mark').textContent, '東京');
  assert.ok(excerpt.textContent.startsWith('…'));
  assert.ok(excerpt.textContent.includes('<img src=x> 😀'));
  assert.equal(excerpt.querySelector('img'), null);
  assert.equal(document.querySelector('.article-card-title mark').textContent, 'Rust');
});

test('search preserves contextual lowercase in titles and late body snippets', async t => {
  const title = 'İ 😀 ΟΣ ΟΣΑ ΟΣ\u0301';
  const body = `${'前文'.repeat(150)} İ 😀 ΟΣ after`;
  const article = { ...articles[0], title, body, text: `${title}\n${body}`.toLowerCase(), excerpt: 'unrelated excerpt' };
  const { document } = await browser(t, 'search.js', `?q=${encodeURIComponent('ΟΣ')}`, async () => ({ ok: true, json: async () => [article] }));
  assert.match(document.getElementById('search-status').textContent, /1件/);
  const titleLink = document.querySelector('.article-card-title a');
  assert.equal(titleLink.textContent, title);
  assert.deepEqual([...titleLink.childNodes].map(node => [node.textContent, node.nodeName === 'MARK']), [
    ['İ 😀 ', false], ['ΟΣ', true], [' ΟΣΑ ', false], ['ΟΣ', true], ['\u0301', false],
  ]);
  const excerpt = document.querySelector('.article-card-excerpt');
  assert.equal(excerpt.querySelector('mark').textContent, 'ΟΣ');
  assert.ok(excerpt.textContent.startsWith('…'));
  assert.ok(excerpt.textContent.includes('İ 😀 ΟΣ after'));
});

test('search maps lowercase expansions and contextual matches in fallback excerpts', async t => {
  const title = 'İ 😀 ΟΣ';
  const body = 'no body match';
  const article = { ...articles[0], title, body, text: `${title}\n${body}`.toLowerCase(), excerpt: title };
  const { document } = await browser(t, 'search.js', `?q=${encodeURIComponent('i\u0307 ος')}`, async () => ({ ok: true, json: async () => [article] }));
  assert.match(document.getElementById('search-status').textContent, /1件/);
  for (const selector of ['.article-card-title a', '.article-card-excerpt']) {
    const node = document.querySelector(selector);
    assert.equal(node.textContent, title);
    assert.deepEqual([...node.querySelectorAll('mark')].map(mark => mark.textContent), ['İ', 'ΟΣ']);
  }
});

test('an empty query does not fetch the search index', async t => {
  await browser(t, 'search.js', '?q=%20', () => assert.fail('unexpected fetch'));
});

test('static preview serves the referenced scripts and searchable documents', { skip: !process.env.STATIC_SITE_URL }, async () => {
  const base = process.env.STATIC_SITE_URL;
  const response = await fetch(base);
  assert.ok(response.ok);
  const dom = new JSDOM(await response.text(), { url: base });
  try {
    const scripts = [...dom.window.document.querySelectorAll('script[src]')];
    for (const name of ['nav.js', 'search.js']) {
      assert.ok(scripts.some(script => new URL(script.src).pathname === `/js/${name}`));
    }
    for (const script of scripts) {
      const asset = await fetch(script.src);
      assert.ok(asset.ok, script.src);
      assert.match(asset.headers.get('content-type'), /javascript/);
    }
    const response = await fetch(new URL('/search-index.json', base));
    assert.ok(response.ok);
    const records = await response.json();
    assert.ok(records.length > 0);
    const article = await fetch(new URL(records[0].url, base));
    assert.ok(article.ok);
    assert.ok(dom.window.document.querySelector('[data-static-search="true"]'));
  } finally {
    dom.window.close();
  }
});

test('custom home keeps search pagination on the dedicated search page', async t => {
  const html = fixture.replace('data-static-search="true"', 'data-static-search="true" data-search-url="/search/" data-all-periods-url="/all/"');
  for (const period of ['', '&year=2026&month=9']) {
    const { document } = await browser(t, 'search.js', `search/?q=rust&page=2${period}`, async () => ({ ok: true, json: async () => articles }), html);
    assert.match(document.getElementById('search-status').textContent, /5件/);
    for (const link of document.querySelectorAll('nav.pagination a')) {
      const url = new URL(link.href);
      assert.equal(url.pathname, '/search/');
      assert.equal(url.searchParams.get('q'), 'rust');
      if (period) assert.equal(url.searchParams.get('month'), '9');
    }
    assert.equal(document.getElementById('clear-search').pathname, period ? '/archive/2026/09/' : '/all/');
  }
  const { navigations } = await browser(t, 'search.js', 'search/?year=2026&month=9', undefined, html);
  assert.deepEqual(navigations, ['/archive/2026/09/']);
});

test('all-period selection preserves search without changing the clear-search destination', async t => {
  const records = [...articles, { ...articles[0], month: 8 }];
  const fetch = async () => ({ ok: true, json: async () => records });
  for (const allUrl of ['/', '/all/']) {
    const html = fixture
      .replace('<option data-href="/">', `<option data-href="${allUrl}" data-search-href="/search/">`)
      .replace('data-static-search="true"', `data-static-search="true" data-search-url="/search/" data-all-periods-url="${allUrl}"`);
    for (const term of ['rust', '', '   ']) {
      const query = `archive/2026/09/?q=${encodeURIComponent(term)}&year=2026&month=9`;
      const { document, navigations } = await browser(t, ['nav.js', 'search.js'], query, fetch, html);
      if (term.trim()) {
        assert.match(document.getElementById('search-status').textContent, /5件/);
        assert.equal(document.getElementById('clear-search').pathname, '/archive/2026/09/');
      }
      const select = document.querySelector('[data-period-filter]');
      select.selectedIndex = 0;
      select.dispatchEvent(new document.defaultView.Event('change'));
      const url = new URL(navigations[0]);
      assert.equal(url.pathname, term.trim() ? '/search/' : allUrl);
      assert.equal(url.searchParams.get('q'), term.trim() || null);
      assert.equal(url.searchParams.has('year'), false);
      assert.equal(url.searchParams.has('month'), false);
      if (term.trim()) {
        const all = await browser(t, ['nav.js', 'search.js'], url.pathname.slice(1) + url.search, fetch, html);
        assert.match(all.document.getElementById('search-status').textContent, /6件/);
        assert.equal(all.document.getElementById('clear-search').pathname, allUrl);
        assert.equal(all.document.querySelector('[data-period-filter]').selectedIndex, 0);
      }
    }
  }
});

test('scheduled taxonomy pages preserve publication order for tied update times', async t => {
  const rows = [4, 2, 3, 1].map(id => ({
    ...articles[0], url: `/posts/${id}/`, published_at: 100,
    updated_at_ms: id === 3 ? 200 : 150,
    tags: [{ url: '/tag/rust/' }], categories: [{ url: '/category/dev/' }],
  }));
  for (const [kind, slug] of [['tag', 'rust'], ['category', 'dev']]) {
    const html = `<body data-schedule-at="100"><div data-static-listing data-per="2" data-taxonomy="${kind}"></div></body>`;
    for (const [sort, expected] of [['', [4, 2, 3, 1]], ['updated/', [3, 4, 2, 1]]]) {
      for (const page of [1, 2]) {
        const query = `${kind}/${slug}/${sort}?page=${page}`;
        const { document } = await browser(t, 'search.js', query, async () => ({ ok: true, json: async () => rows }), html, 100);
        const paths = [...document.querySelectorAll('.article-card-title a')].map(a => a.pathname);
        assert.deepEqual(paths, expected.slice(2 * page - 2, 2 * page).map(id => `/posts/${id}/`), query);
      }
    }
  }
});

test('one static build reveals scheduled listings and search at the browser clock boundary', async t => {
  const due = Date.parse('2030-01-01T09:00:00+09:00');
  const records = [
    { ...articles[1], url: '/posts/scheduled/', published_at: due },
    { ...articles[0], url: '/posts/existing/', published_at: due - 1000 }
  ];
  const html = fixture.replace('<body>', `<body data-schedule-at="${due}">`)
    .replace('data-static-search="true"', 'data-static-search="true" data-search-url="/search/" data-all-periods-url="/all/"')
    .replace('data-per="2"></div>', 'data-per="1"><a href="/posts/existing/">Existing</a></div>');
  const fetchIndex = async () => ({ ok: true, json: async () => records });
  for (const [now, expected] of [[due - 1, 'existing'], [due, 'scheduled']]) {
    for (const query of ['', '?q=rust']) {
      const { document } = await browser(t, 'search.js', query, fetchIndex, html, now);
      const links = [...document.querySelectorAll('#index-results a[href^="/posts/"]')];
      assert.ok(links.length > 0);
      assert.ok(links.every(link => link.pathname === `/posts/${expected}/`));
      if (now === due) {
        const option = document.querySelector('[data-period-filter] option:last-child');
        assert.equal(option.dataset.searchHref, '/search/?year=2026&month=09');
      }
    }
  }
});

test('one export reveals a deprecated article’s successor at publication', {
  skip: !process.env.RUST_BLOG_TOOLS_DIR && 'Set RUST_BLOG_TOOLS_DIR to run the exporter',
}, async t => {
  const root = mkdtempSync(path.join(require('node:os').tmpdir(), 'scheduled-successor-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dir = path.join(root, 'articles');
  const fixed = path.join(root, 'fixed');
  const out = path.join(root, 'dist');
  mkdirSync(dir);
  mkdirSync(fixed);
  const due = Date.parse('2999-01-01T00:00:00Z');
  const target = 'guide #2';
  const title = 'New <guide> & tools';
  for (const article of [
    { slug: 'old', deprecated: true, successor: target },
    { slug: 'older', deprecated: true, successor: 'old' },
    { slug: 'plain', deprecated: true },
    { slug: 'earlier', created_at: new Date(due - 1000).toISOString() },
    { slug: target, title, created_at: new Date(due).toISOString() },
  ]) {
    const matter = { title: article.slug, created_at: '2020-01-01', tags: [], categories: [], ...article };
    writeFileSync(path.join(dir, article.slug + '.md'), '---\n' + JSON.stringify(matter) + '\n---\nBody\n');
  }
  require('node:child_process').execFileSync('sh', ['docker/export-articles.sh'], {
    env: { ...process.env, ARTICLE_PATH: dir, FIXED_CONTENT_PATH: fixed, EXPORT_OUTPUT_DIR: out },
  });

  const records = JSON.parse(readFileSync(path.join(out, 'search-index.json'), 'utf8'));
  for (const slug of ['old', 'older', 'plain']) {
    const html = readFileSync(path.join(out, 'posts', slug, 'index.html'), 'utf8');
    for (const now of [due - 1001, due - 1, due]) {
      const { document } = await browser(t, path.join(out, 'js/search.js'), 'posts/' + slug + '/',
        async () => ({ ok: true, json: async () => records }), html, now);
      const notice = document.querySelector('.article-deprecated');
      assert.ok(notice.textContent.startsWith('この記事の内容は古いです'));
      const links = [...notice.querySelectorAll('a')].map(a => [a.textContent, a.getAttribute('href')]);
      if (slug === 'older') assert.deepEqual(links, [['old', '/posts/old/']]);
      else if (slug === 'old' && now === due) assert.deepEqual(links, [[title, '/posts/guide%20%232/']]);
      else {
        assert.deepEqual(links, []);
        assert.equal(notice.textContent, 'この記事の内容は古いです');
      }
    }
  }
});
