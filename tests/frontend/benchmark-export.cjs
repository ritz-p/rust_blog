const { execFileSync } = require('node:child_process');
const { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } = require('node:fs');
const path = require('node:path');

const count = Number(process.argv[2]);
if (![1000, 5000].includes(count) || !process.argv[3]) throw new Error('Expected size and output directory');
const archive = path.resolve(process.argv[3], 'site.tar');
const tools = path.resolve(process.env.RUST_BLOG_TOOLS_DIR || '.ci-tools');
const root = mkdtempSync('/tmp/rust-blog-benchmark-');
try {
  generate();
} finally {
  rmSync(root, { recursive: true, force: true });
}

function generate() {
  const articles = path.join(root, 'articles');
  const fixed = path.join(root, 'fixed');
  const config = path.join(root, 'config.toml');
  const output = path.join(root, 'dist');
  mkdirSync(articles);
  mkdirSync(fixed);
  writeFileSync(config, '[common]\nsite_name = "Benchmark"\ntimezone = "Asia/Tokyo"\narticles_per_page = 20\n');
  for (let i = 0; i < count; i++) {
    const slug = 'entry-' + String(i).padStart(5, '0');
    const matter = {
      slug, title: '検証記事 ' + slug,
      created_at: new Date(Date.UTC(2020, 0, 1, i)).toISOString(),
      tags: ['tag-' + i % 10], categories: ['category-' + i % 4],
    };
    const text = '日本語の記事で検索と静的出力を確認します。'.repeat(20);
    writeFileSync(path.join(articles, slug + '.md'), `---\n${JSON.stringify(matter)}\n---\n## 見出し\n\n${text} needle-${slug}\n`);
  }

  const env = {
    ...process.env, DATABASE_URL: 'sqlite://' + path.join(root, 'blog.db') + '?mode=rwc',
    RUST_BLOG_CONFIG_PATH: config, ARTICLE_PATH: articles, FIXED_CONTENT_PATH: fixed,
    RUST_BLOG_CONTENT_DIR: root, RUST_BLOG_REQUIRE_CREATED_AT: '1',
    RUST_BLOG_TEMPLATES_DIR: existsSync(path.join(tools, 'templates')) ? path.join(tools, 'templates') : path.resolve('templates'),
  };
  const stats = { count };
  for (const [command, ...args] of [['migration', 'up'], ['seed'], ['export', output]]) {
    const start = performance.now();
    execFileSync(path.join(tools, command), args, { cwd: root, env, stdio: ['ignore', 'ignore', 'inherit'] });
    stats[command + 'Ms'] = Math.round(performance.now() - start);
  }
  stats.indexBytes = statSync(path.join(output, 'search-index.json')).size;
  if (JSON.parse(readFileSync(path.join(output, 'search-index.json'))).length !== count) {
    throw new Error('Incomplete search index');
  }
  console.log(JSON.stringify(stats));
  execFileSync('tar', ['-C', output, '-cf', archive, '.']);
}
