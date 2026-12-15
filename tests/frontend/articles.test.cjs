const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { JSDOM } = require('jsdom');

function assertFootnoteLinks(content) {
  const notes = content.querySelectorAll('#footnote-1');
  assert.equal(notes.length, 1, 'article 46: unique footnote target');
  const references = content.querySelectorAll('sup[id^="footnote-ref-"]');
  const returns = notes[0].parentElement.querySelectorAll('a[href^="#footnote-ref-"]');
  assert.equal(references.length, 2, 'article 46: repeated reference');
  assert.equal(returns.length, 2, 'article 46: one return link per reference');
  for (const [index, reference] of references.entries()) {
    const id = `footnote-ref-1-${index + 1}`;
    assert.equal(reference.id, id);
    assert.equal(content.querySelectorAll(`#${id}`).length, 1, `unique target ${id}`);
    assert.equal(reference.querySelector('a')?.getAttribute('href'), '#footnote-1', `from ${id}`);
    assert.equal(returns[index].getAttribute('href'), `#${id}`, `return to ${id}`);
  }
}

const base = process.env.STATIC_SITE_URL;
test('confirmation articles preserve code and display conditions through nginx', { skip: !base && 'Set STATIC_SITE_URL to check the exported fixtures' }, async () => {
  for (const number of [31, 33, 34, 35, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50]) {
    const response = await fetch(new URL(`/posts/${number}/`, base));
    assert.equal(response.status, 200, `article ${number}`);
    const dom = new JSDOM(await response.text());
    try {
      const content = dom.window.document.querySelector('.content.is-medium');
      assert.ok(content, `article ${number}`);
      const notice = dom.window.document.querySelector('.article-deprecated');
      assert.equal(Boolean(notice), number === 50, `deprecated notice ${number}`);
      if (notice) {
        assert.equal(notice.textContent, 'この記事の内容は古いです');
        assert.equal(notice.nextElementSibling, content);
        assert.equal(notice.getAttribute('role'), 'note');
      }
      const source = readFileSync(`content/articles/${number}.md`, 'utf8').replaceAll('\r\n', '\n');
      const blocks = [...source.matchAll(/^```[^\n]*\n([\s\S]*?)^```/gm)];
      const rendered = [...content.querySelectorAll('pre code')];
      assert.equal(rendered.length, blocks.length, `code block count ${number}`);
      for (const [index, block] of blocks.entries()) {
        assert.equal(rendered[index].textContent, block[1], `source retained: ${number}/${index}`);
        if (number !== 31) assert.ok(rendered[index].querySelector('[class*="syntax-"]'), `highlight ${number}/${index}`);
      }
      if (number === 44) {
        for (const token of ['powershell', 'variable', 'operator', 'string']) {
          assert.ok(content.querySelector(`pre code .syntax-${token}`), `article 44: missing PowerShell ${token}`);
        }
      }
      if (number === 46) assertFootnoteLinks(content);
      if ([31, 46].includes(number)) {
        const toc = content.querySelector('nav.table-of-contents');
        assert.ok(toc, `TOC present ${number}`);
        const links = toc.querySelectorAll('a');
        assert.ok(links.length > 0, `TOC links ${number}`);
        for (const link of links) {
          assert.ok(dom.window.document.getElementById(decodeURIComponent(link.hash.slice(1))), `TOC target ${number}`);
        }
      }
      if (number === 38) assert.equal(content.querySelector('nav.table-of-contents'), null);
      if (number === 47) assert.equal(content.textContent.trim(), '');
      if (number === 48) {
        const image = content.querySelector('img');
        assert.ok(image.alt);
        assert.equal((await fetch(new URL(image.getAttribute('src'), base))).status, 200);
      }
    } finally { dom.window.close(); }
  }
});
