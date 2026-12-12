# 古い記事の注意表示

記事 Markdown の YAML フロントマターに `deprecated: true` を指定すると、本文と目次の前に「この記事の内容は古いです」をオレンジ色の notice で表示します。目次の `table_of_contents` と同じく記事ごとの設定で、省略時または `false` の場合は表示しません。

```yaml
---
title: 古い記事
slug: old-article
deprecated: true
tags: []
categories: []
---
```

既存 DB には最初に `docker compose exec web cargo run -p migration -- up` を実行してください。既存記事は `false` になります。

設定を変更したら seed を再実行します。静的サイトでは export 後に `static` を `--force-recreate` で再作成してください。記事の公開・非公開や本文は変更しません。設定を削除するか `false` に戻して seed すると注意表示を解除できます。

Markdown 整形 CLI は真偽値を検証し、DB からの Markdown 書き出しでも設定を保持します。確認用の記事は `content/articles/50.md` です。

`successor: current-guide` を併記すると、注意欄からその slug の記事へ移動できます。seed は自己参照と、削除済みまたは存在しない後継記事をエラーにします。

予約公開の後継記事へのリンクは、公開時刻以降に旧記事を開くと表示されます。予約記事を含めて export 済みの静的サイトでは、JavaScript が注意欄を更新するため、公開時刻に再 export する必要はありません。

## 経過日数による自動表示

`blog_config.toml` の `[common]` に `age_notice_days = 365` のように正の整数を指定します。公開時刻はサイトのタイムゾーン（既定は UTC）または記事に指定した UTC オフセットで解釈します。公開の瞬間から24時間を1日と数え、指定日数に達した時点で自動表示します。静的ページでは再読み込み時のブラウザ時刻で判定します。手動の非推奨指定と後継記事リンクが優先されます。固定ページは対象外です。
