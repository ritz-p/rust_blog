const assert = require('node:assert/strict');
const { execFileSync, spawn } = require('node:child_process');
const { once } = require('node:events');
const { globSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const { createInterface } = require('node:readline');
const { test } = require('node:test');
const { browser } = require('./browser.cjs');

const tools = process.env.RUST_BLOG_TOOLS_DIR;
const publication = '2031-01-01T00:00:00+09:00';
const due = Date.parse(publication);

function clock(now) {
  const [library] = globSync('/usr/lib/*/faketime/libfaketime.so.1');
  assert.ok(library, 'Install libfaketime or rebuild the web image');
  return {
    TZ: 'UTC', LD_PRELOAD: library, FAKETIME_DONT_FAKE_MONOTONIC: '1',
    FAKETIME: new Date(now).toISOString().slice(0, -1).replace('T', ' '),
  };
}

function exportSeries(root) {
  const articles = path.join(root, 'articles');
  const fixed = path.join(root, 'fixed');
  const config = path.join(root, 'config.toml');
  const db = path.join(root, 'blog.db');
  const out = path.join(root, 'dist');
  mkdirSync(articles);
  mkdirSync(fixed);
  writeFileSync(config, '[common]\ntimezone = "Asia/Tokyo"\nsite_name = "Test"\n');
  for (const [order, slug, created_at] of [
    [1, 'a', '2030-12-12'], [2, 'b', publication], [3, 'c', '2030-12-31'],
  ]) {
    const matter = {
      slug, title: slug.toUpperCase(), created_at, tags: [], categories: [],
      series: { id: 'intro', title: 'Intro', order },
      ...(slug === 'a' && { deprecated: true, successor: 'b' }),
    };
    const body = slug === 'b' ? 'Rust [A](/posts/a/)' : 'Rust';
    writeFileSync(path.join(articles, slug + '.md'), `---\n${JSON.stringify(matter)}\n---\n${body}\n`);
  }
  execFileSync('sh', ['docker/export-articles.sh'], {
    env: {
      ...process.env, ...clock(due - 1), ARTICLE_PATH: articles, FIXED_CONTENT_PATH: fixed,
      RUST_BLOG_CONFIG_PATH: config, EXPORT_OUTPUT_DIR: out, EXPORT_DATABASE_PATH: db,
    },
  });
  return { out, db, config };
}

async function startServer(t, { db, config }, now) {
  const child = spawn(path.join(tools, 'rust_blog'), {
    stdio: ['ignore', 'pipe', 'inherit'], timeout: 30000, killSignal: 'SIGKILL',
    env: {
      ...process.env, ...clock(now), DATABASE_URL: 'sqlite://' + db, RUST_BLOG_CONFIG_PATH: config,
      ROCKET_ADDRESS: '127.0.0.1', ROCKET_PORT: '0', ROCKET_CLI_COLORS: 'false', ROCKET_LOG_LEVEL: 'normal',
    },
  });
  const exited = once(child, 'exit');
  t.after(async () => {
    child.kill();
    await exited;
  });
  const lines = createInterface({ input: child.stdout });
  for await (const line of lines) {
    const match = line.match(/Rocket has launched from (http:\/\/127\.0\.0\.1:\d+)/);
    if (match) return match[1];
  }
  assert.fail('Rocket exited before announcing its URL');
}

function visibleLinks(document, selector) {
  return [...document.querySelectorAll(selector)]
    .filter(link => !link.closest('[hidden]'))
    .map(link => link.origin === document.location.origin ? link.pathname : link.href);
}

test('JST month rollover updates the series, references and successor together', {
  skip: !tools && 'Set RUST_BLOG_TOOLS_DIR to the check tools directory',
}, async t => {
  const root = mkdtempSync(path.join(tmpdir(), 'scheduled-series-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const site = exportSeries(root);
  const scripts = ['nav.js', 'search.js'].map(name => path.join(site.out, 'js', name));
  const index = readFileSync(path.join(site.out, 'search-index.json'), 'utf8');
  const fetchIndex = async url => ({ ok: url === '/search-index.json', json: async () => JSON.parse(index) });

  for (const now of [due - 1, due, due + 1]) {
    await t.test(new Date(now).toISOString(), async t => {
      const server = await startServer(t, site, now);
      const published = now >= due;
      for (const mode of ['static', 'server']) {
        const isStatic = mode === 'static';
        const slash = isStatic ? '/' : '';
        const [a, b, c] = ['a', 'b', 'c'].map(slug => '/posts/' + slug + slash);
        async function page(url) {
          let html;
          if (isStatic) {
            html = readFileSync(path.join(site.out, url.split('?')[0], 'index.html'), 'utf8');
          } else {
            const response = await fetch(server + url, { redirect: 'error' });
            assert.equal(response.status, 200, mode + ' ' + url);
            html = await response.text();
          }
          const { document } = await browser(t, isStatic ? scripts : [], url.slice(1), fetchIndex, html, now);
          if (isStatic) {
            for (const script of scripts) {
              const src = '/js/' + path.basename(script);
              assert.ok([...document.scripts].some(tag => new URL(tag.src, document.URL).pathname === src),
                `Missing ${src} on ${url}`);
            }
          }
          return document;
        }
        if (isStatic || published) {
          assert.equal((await page(b)).querySelector('#post-title')?.textContent, 'B', mode + ' direct B');
        } else {
          assert.equal((await fetch(server + b, { redirect: 'error' })).status, 404, 'server direct B before publication');
          assert.equal((await page(c)).querySelector('#post-title')?.textContent, 'C', 'server next C');
        }
        const article = await page(a);
        assert.deepEqual(visibleLinks(article, '[data-series-order] ol a'), published ? [a, b, c] : [a, c], mode + ' series');
        assert.deepEqual(visibleLinks(article, '[data-series-links] a'), [published ? b : c], mode + ' next');
        assert.deepEqual(visibleLinks(article, '[data-backlinks] a'), published ? [b] : [], mode + ' backlinks');
        assert.deepEqual(visibleLinks(article, '.article-deprecated a'), published ? [b] : [], mode + ' successor');

        const search = '/search' + slash + '?q=rust';
        const january = isStatic ? '/?year=2031&month=01' : '/archive/2031/01';
        for (const [url, expected] of [
          ['/archive/2030/12' + slash, [c, a]],
          ...(published ? [[january, [b]]] : []),
          [search, published ? [b, c, a] : [c, a]],
          [search + '&year=2031&month=01', published ? [b] : []],
          [search + '&year=2030&month=12', [c, a]],
        ]) {
          assert.deepEqual(visibleLinks(await page(url), '.article-card-title a'), expected, mode + ' ' + url);
        }
      }
    });
  }
});
