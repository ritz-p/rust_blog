# Testing Guide

主な既存テストの観点をまとめています。テスト追加前に該当 Rust モジュール内のテストと `tests/frontend/` を確認し、既存の検証と重複しないようにします。

## 実行方法

ワークスペースルートで実行:

```bash
docker compose run --rm web cargo test --workspace
```

develop 向け PR の Cargo Test は、Rust ソース、Cargo manifest / lockfile、`.env`、
Rust・ブログ設定、テスト workflow に加え、`ci/Dockerfile`、`docker-compose.yml`、
`docker-compose.ci.yml`、`.dockerignore`、`.github/actions/prepare-checks/action.yml`
の変更時に実行します。CSS・JavaScript・テンプレート・記事・画像・ドキュメントのみの変更では実行しません。
Markdown・JavaScript・静的配信の検証は [CI の構成](ci-checks.md) と [開発手順](../README.md#開発) を参照してください。

## テスト観点一覧

### ページング (`core/src/domain/page.rs`)

- `Page::new_from_query`
  - クエリ未指定時のページ番号 `1` と、呼び出し側から渡したページサイズ
  - クエリ指定時の値反映
- `Page::normalize`
  - `number` の最小値補正
  - `per` の下限・上限クランプ
- `PageInfo::new`
  - `total_pages` の算出
  - `has_prev` / `has_next` の境界判定
  - `prev_page` / `next_page` の境界値
- `PageInfo::get_prev_url` / `get_next_url`
  - ページ遷移不可時に空文字を返す
  - `sort_key` 付き URL 生成
- `PageInfo::navigation` / `get_page_url`
  - 現在ページの前後3ページと端のページへのリンク
  - ページサイズ・並び順を保持した URL 生成

### 共通設定 (`core/src/utils/config.rs`)

- TOML から `CommonConfigMap` を読み取れること
- 指定テーブルキーの抽出ができること
- 存在しないテーブルキーでエラーになること
- `load_config` 相当の処理で以下が保証されること
  - 必須キー欠落時のデフォルト補完
  - 設定ファイルが無い場合のフォールバック

### Seed パス設定 (`core/src/seed/config.rs`)

- `PathConfig::new` のデフォルト値
- `PathConfig::new` の指定値反映
- `PathConfig::update` が全フィールドを更新すること

### Markdown Seed 解析 (`core/src/seed/markdown.rs`)

- `markdown_files`
  - 再帰的に `.md` ファイルのみ収集すること
- `parse_markdown_to_front_matter`
  - Front Matter と本文の分離
  - YAML 不正時のエラー
  - 区切り (`---`) 不足時にエラーを返すこと
  - `date` エイリアスと日付省略時の解析
- `parse_markdown_to_fixed_content_matter`
  - Front Matter と本文の分離
- 記事・固定ページの UTF-8 BOM と LF / CRLF の処理

### ルートハンドラ (`core/src/route/get/`)

- 詳細ページ (`/tag/<slug>`, `/category/<slug>`)
  - `sort_key` 未指定時に `created_at` を使うこと
  - `excerpt` が無い記事で本文から抜粋が生成されること
  - 対象が存在しない時に `404` を返すこと
  - 想定外 DB エラー時に `500` を返すこと
- 記事一覧・アーカイブ (`index.rs`)
  - 本文検索、月別絞り込み、JST の月境界
  - 設定したページサイズとクエリによる上書き
  - 検索語・対象月を保持したページング URL
- 記事詳細 (`article.rs`)
  - ハイライト済みコードと対応する CSS の配信
  - deprecated の注意表示と本文より前の配置、未指定記事での非表示

### Seed (`core/src/seed.rs`, `core/src/seed/`)

- 記事の新規登録・更新・削除、Front Matter の検証
- 公開日時の指定・省略・JST と UTC の解釈
- タグ・カテゴリの同期と記事単位のロールバック
- ファイル単位のエラー集約と後続ファイルの処理
- slug の事前検証と、Git 履歴に基づく更新日時

### 静的出力 (`core/src/static_site.rs`, `core/src/static_site/output.rs`)

- 公開日時による記事の除外、検索インデックスと静的 URL
- テンプレート・CSS・JavaScript・設定した画像ディレクトリの反映
- 不正な slug による出力開始前の失敗
- 生成・切り替え失敗時の旧出力保持と、成功時の古いファイル削除

静的 HTML の配信と内部リンクは [リンク検証](link-checks.md) も参照してください。

## 大量記事の性能測定

Linux または WSL のリポジトリ直下で実行します。開発用 web コンテナと [Playwright の Chromium](ci-checks.md#browser-tests) を使います。計測は手動です。

```sh
docker compose up -d web
docker compose exec -T web npm ci
docker compose exec -T --user root web ./node_modules/.bin/playwright install-deps chromium
docker compose exec -T web ./node_modules/.bin/playwright install chromium
docker compose exec -T web sh docker/build-check-tools.sh
bash docker/benchmark.sh
```

既定の `.ci-tools` は開発用ビルドです。公開版を測る場合は最後の 2 行を次の手順に置き換えます。対象の [配布バンドル](export-bundle-usage.md) をリポジトリ直下に用意してください。

```sh
bundle=rust-blog-export-tools-v20261215-80bfebf2cd21-x86_64-unknown-linux-gnu
mkdir -p .ci-tools
tar -xzf "$bundle.tar.gz" -C .ci-tools
RUST_BLOG_TOOLS_DIR=".ci-tools/$bundle" bash docker/benchmark.sh
```

各件数で web 内の一時ディレクトリに記事と空の SQLite DB を用意します。記事には同じ日本語文を 20 回、検索用の固有語を 1 回、タグ 10 種とカテゴリ 4 種から各 1 件を設定します。1 時間ごとに公開日時をずらし、一覧は 20 件ずつ表示します。画像や外部ページの取得は含みません。

- migration、seed、export はコマンドごとの実時間を各 1 回測定します。記事ファイルの準備、圧縮せずにまとめた tar の受け渡し、nginx の起動時間は含みません。検索データは非圧縮のバイト数です。
- 専用の static コンテナを起動し、新しい Chromium のブラウザーコンテキストで固有語を検索します。同じコンテキストでもう一度、別の固有語で検索します。各 5 組で、ページ遷移開始から正しい 1 件の検索結果が DOM に現れるまでを測り、ミリ秒単位で各回と中央値を出力します。
- 既存の DB・記事・dist は使いません。テスト用の配信ディレクトリとコンテナは終了時に片付けます。

### 公開版の測定例

2026-12-15、上記の公開版、WSL 上の Docker、Ryzen 9 5950X、Node.js 24.24.0、Playwright 1.66.0、Chromium 160.0.8195.19 で測定しました。

| 記事件数 | migration | seed | export | 検索データ | 初回中央値 | 再検索中央値 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 217 ms | 9.438 秒 | 4.308 秒 | 3,337,001 B | 99 ms | 60 ms |
| 5,000 | 229 ms | 64.438 秒 | 89.929 秒 | 16,685,001 B | 237 ms | 192 ms |

件数を 5 倍にしたとき、検索データは 5 倍、export の所要時間は約 21 倍でした。原因の切り分けには処理別の計測と複数回の実行が必要です。

同一マシン上の nginx と合成記事での参考値です。実際の回線速度、長い記事、画像、端末性能によって結果は変わります。
