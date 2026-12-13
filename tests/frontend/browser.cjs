const { readFileSync } = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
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

module.exports = { browser, fixture };
