# Mermaid diagrams

Use a fenced Mermaid block in an article or fixed page.

````markdown
```mermaid
flowchart LR
    Reader --> Blog
```

```mermaid
sequenceDiagram
    Reader->>Blog: GET /posts
    Blog-->>Reader: 200 OK
```
````

Server rendering and static export generate the diagram locally. Each diagram has its own scrollable image and copyable source. If parsing fails, the source remains visible.
