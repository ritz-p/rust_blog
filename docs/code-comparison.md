# コードの変更前後を表示する

同じ言語のフェンスを続けて書き、それぞれに変更前と変更後の全文を記載します。

````markdown
```rust diff=before filename=main.rs
let count = 1;
```

```rust diff=after filename=main.rs
let count = 2;
```
````

変更前には取り消し線、変更後には下線が付きます。各欄のコピー操作ではその版の全文を取得できます。
