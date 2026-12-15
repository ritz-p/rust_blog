const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { accessSync, constants, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');

const archive = path.resolve(process.argv[2]);
const root = mkdtempSync(path.join(tmpdir(), 'rust-blog-bundle-'));
const tools = path.join(root, path.basename(archive, '.tar.gz'));
const site = path.join(root, 'site');
try {
  execFileSync('tar', ['-xzf', archive, '-C', root]);
  for (const name of ['migration', 'seed', 'export', 'check_external_links']) {
    accessSync(path.join(tools, name), constants.X_OK);
  }
  for (const dir of ['articles', 'fixed_contents', 'image', 'icon']) {
    mkdirSync(path.join(site, 'content', dir), { recursive: true });
  }
  const image = 'content/image/fox_girl.png';
  copyFileSync(image, path.join(site, image));
  writeFileSync(path.join(site, 'blog_config.toml'), '[common]\nsite_name = "Bundle test"\ntimezone = "UTC"\n');
  writeFileSync(path.join(site, 'content/articles/check.md'), `---
title: Bundle verification
slug: bundle-check
created_at: 2025-01-01
tags: []
categories: []
---

Archive test body
`);
  const env = {
    ...process.env,
    DATABASE_URL: 'sqlite://' + path.join(site, 'blog.db') + '?mode=rwc',
    ARTICLE_PATH: 'content/articles', FIXED_CONTENT_PATH: 'content/fixed_contents',
    RUST_BLOG_CONFIG_PATH: 'blog_config.toml', RUST_BLOG_REQUIRE_CREATED_AT: '1',
    RUST_BLOG_CONTENT_DIR: 'content', RUST_BLOG_TEMPLATES_DIR: path.join(tools, 'templates'),
  };
  for (const [command, ...args] of [['migration', 'up'], ['seed'], ['export', 'dist']]) {
    execFileSync(path.join(tools, command), args, { cwd: site, env, stdio: 'inherit' });
  }

  const read = file => readFileSync(path.join(site, 'dist', file));
  assert.match(read('index.html').toString(), /Bundle verification/);
  assert.match(read('posts/bundle-check/index.html').toString(), /Archive test body/);
  const index = JSON.parse(read('search-index.json'));
  assert.equal(index.length, 1);
  assert.equal(index[0].title, 'Bundle verification');
  assert.match(index[0].body, /Archive test body/);
  assert.deepEqual(read('image/fox_girl.png'), readFileSync(image));
  for (const file of ['css/site.css', 'js/search.js']) assert.ok(read(file).length, file);
  console.log('Export bundle verified:', path.basename(archive));
} finally {
  rmSync(root, { recursive: true, force: true });
}
