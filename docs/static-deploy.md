# テスト記事の一括 export と Cloudflare 公開

`content/articles/*.md` の全記事と `content/fixed_contents/*.md` の固定ページを、
一時 SQLite DB に取り込んで `dist/` へ静的出力します。
既存の `blog.db` は変更しません。`dist/` は実行ごとに再生成されます。
`deleted: true` の記事は公開対象に含まれません。

export は出力先と同じ親ディレクトリの一時領域で全ファイルを生成し、必須ファイルを確認してから出力先を置き換えます。生成に失敗した場合は前回の出力を保持します。置き換え時のエラーでは旧出力を復元し、復元にも失敗した場合はエラーに表示する `previous` ディレクトリに旧出力を保持します。成功した再出力では削除済み記事のファイルも除去されます。

同時 export は親ディレクトリの `.出力名.export.lock` で防止します。プロセスを強制終了した場合は、実行中の export がないことと旧出力の所在を確認してから残ったロックを削除してください。ディレクトリの切り替えは2回の rename を使うため、切り替え中の短い空白や OS 停止時まで保証するものではありません。

本番 Docker でホストへ出力する場合、出力ディレクトリ自体を bind mount すると rename できません。親ディレクトリをマウントし、その配下へ出力してください。

```sh
docker build -f prod/Dockerfile -t rust-blog-prod-local .
docker run --rm -v "${PWD}/data:/data" -v "${PWD}/artifact:/export" rust-blog-prod-local export /export/dist
```

この例では既存の `data/blog.db` からホストの `artifact/dist/` に出力します。本番 entrypoint は migration を実行しますがテスト記事の seed は実行しません。従来の `-v "${PWD}/dist:/app/dist" ... export` は出力先がマウントポイントになるため利用できません。上記の親ディレクトリマウントへ移行してください。標準の `static` サービスは `dist/` を参照するため、`artifact/dist/` をプレビューするときはその bind mount も変更して再作成します。

## 記事の作成日時

静的 export では記事の Front Matter に `created_at`（別名 `date`）が必須です。
未指定の記事があると export を停止します。毎回一時 DB を作るため、
日付を省略すると seed の実行日時が CREATE DATE になってしまうのを防ぎます。

```yaml
created_at: "2026-09-20T10:00:00+09:00"
```

オフセットを省略した日時は `blog_config.toml` の `[common].timezone` で解釈し、日付のみの `"2026-09-20"` はそのタイムゾーンの午前0時として扱います。未設定時は UTC です。

```toml
[common]
timezone = "Asia/Tokyo"
```

日時の表示、月別アーカイブ、検索の年月もこの設定を使います。夏時間などで曖昧または存在しない現地時刻には、RFC3339 のオフセットを明示してください。従来どおり日本時間で扱う場合は、設定を追加してから seed と export を実行します。
既存の日付未指定記事には Git 履歴の初回登録日時を補いました。
実際の公開日時と異なる場合は `created_at` を修正してください。
通常のサーバー向け seed は従来どおり、日付省略時に既存 DB の作成日時を維持します。

## ローカルで生成・確認

```sh
docker compose up -d web
docker compose exec -T web sh docker/export-articles.sh
docker compose up -d --force-recreate static
```

`http://localhost:18081/` を開いて一覧・記事・画像を確認します。
記事を追加・編集したときも同じ export コマンドを実行します。
export は出力ディレクトリを作り直すため、実行後は上記のコマンドで
`static` コンテナも再作成してマウントを更新します。

## GitHub Actions で生成

CI は静的サイトを `static-site`、その生成に使った SQLite DB を
`static-site-database`（`blog.db`）として個別のアーティファクトに保存します。
DB は `dist/` の外に配置するため、Cloudflare の公開対象には含まれません。
DB は SQLite のバックアップ機能で単独のファイルに保存します。

ローカルで DB も保存する場合:

```sh
docker compose exec -T -e EXPORT_DATABASE_PATH=artifact/static-export/blog.db web sh docker/export-articles.sh
```

`EXPORT_DATABASE_PATH` を省略した場合は、従来どおり一時 DB を実行後に削除します。
保存先には公開ディレクトリの外を指定してください。

入力パスと出力先は `.github/workflows/deploy_static.yml` の `env` で設定します。
これらを `docker compose exec -e` でコンテナへ渡します。
`docker/export-articles.sh` はリポジトリ直下から実行し、環境変数を読み込みます。
ローカルで未指定の場合は既存の標準配置を使います。

サーバーと export の設定ファイルは `RUST_BLOG_CONFIG_PATH` で指定できます。

`[common]` の `articles_per_page = 10` で、記事一覧の1ページあたりの件数を設定できます。
未設定・0・不正な値の場合は10件です。件数の上限は設けていません。
トップ・年月別・タグ別・カテゴリ別の一覧に適用され、サーバーと静的exportで共通です。
サーバーではURLの `per` パラメーターが指定されている場合、その値を優先します。

サーバーの既定値は `blog_config.toml` です。サイト名・画像ディレクトリなどの共通設定に使います。seed も記事区分とタイムゾーンの設定を読みます。`[common].timezone` の既定値は UTC です。タグ・カテゴリは各記事のフロントマターだけで指定します。
`[common]` の `image_dir` / `icon_dir` はサーバーの配信元と export のコピー元に共通です。
指定時は `RUST_BLOG_CONTENT_DIR` より優先し、相対パスは作業ディレクトリ基準です。
未指定時の export は従来どおりコンテンツディレクトリ配下の `image` / `icon` を使います。

変更を GitHub のデフォルトブランチへ反映した後、Actions の
**Export articles and deploy** → **Run workflow** を実行します。
`deploy` がオフなら Cloudflare の認証なしで export だけ実行できます。
生成した HTML・画像などは `static-site` artifact としてダウンロードできます。

## Cloudflare へデプロイ

1. Cloudflare アカウントを用意し、Account ID を確認します。
2. API Tokens で **Edit Cloudflare Workers** テンプレートからトークンを作成し、
   対象アカウントに範囲を限定します。
3. GitHub リポジトリの Settings → Secrets and variables → Actions に
   `CLOUDFLARE_API_TOKEN` と `CLOUDFLARE_ACCOUNT_ID` を repository secrets として登録します。
   トークンをファイルへ書き込む必要はありません。
4. **Run workflow** で `deploy` をオンにして実行します。

`wrangler.toml` の `name`（現在は `test-static-blog`）で Workers Static Assets に公開します。
同じ名前の Worker がある場合は、そのデプロイが更新されます。
現在の設定は `workers_dev = false`・`preview_urls = false` です。
Cloudflare 側で対象 Worker に設定したカスタムドメインや route を確認してアクセスしてください。
workers.dev で公開する場合は、`workers_dev` の設定とアカウントのサブドメインを別途用意します。

公開先では Rust サーバーや SQLite を動かさず、生成済みファイルを配信します。
この構成に D1 や Containers の契約は不要です。
記事更新時は workflow を再実行して生成・公開します。

## 公開結果を確認する

デプロイした場合だけ、同じジョブ内で `https://test.prgrm.work` のトップ、記事 46、検索ページ、検索インデックス、検索スクリプト、画像を取得します。HTTP 200、ファイルの種類、展開後の内容が今回の成果物と一致することを確認します。各 URL は 10 秒でタイムアウトし、失敗したものだけ 5 秒間隔で最大 6 回まで試します。失敗時はログに対象と理由を残します。公開後の検査なので、自動で旧版には戻しません。

ローカルの静的プレビューでも同じ照合を実行できます。

```sh
docker compose exec -T web node tests/frontend/check-deployment.cjs http://static dist
```

公式手順: https://developers.cloudflare.com/workers/ci-cd/external-cicd/github-actions/
