# Markdown の折りたたみ

記事・固定ページで、開閉できる補足を記述できます。区切りは行頭に置きます。

````markdown
:::details 実行ログを表示
```text
Plan: 2 to add.
```
:::
````

クリック、タップ、または見出しにフォーカスして Enter・Space で開閉します。

## 本文中の注記

引用の最初の行に `[!NOTE]`、`[!TIP]`、`[!IMPORTANT]`、`[!WARNING]`、`[!CAUTION]` を指定できます。続く引用には通常の Markdown を使用できます。

```markdown
> [!WARNING]
> この操作の前に、現在の設定を保存してください。
```
