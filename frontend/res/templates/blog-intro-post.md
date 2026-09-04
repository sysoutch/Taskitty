# Welcome to the Blog — your first post from Taskitty

Hello, and welcome! This is the **intro preset** that ships with Taskitty's Blog studio. It doubles as an example blog post: everything below is real Markdown, rendered live in the preview pane while you read it in the editor.

## Why this post exists

The Blog studio pairs a Markdown source pane with an instant rendered preview. Instead of staring at a blank page, open a fresh draft and pick **Start with intro post** — the title field fills from the heading above, and this body loads straight into the editor so you can inspect every element while it renders on the right.

## What you can do with it

- Treat it as a **template**: keep the structure and swap in your own text.
- Copy any element's Markdown syntax here for use in your own drafts.
- Publish it unchanged — an intro post like this is exactly what a new blog needs on day one.

> Tip: **Save a local Taskitty draft** keeps work inside your workspace only. Publishing sends the post to your configured endpoint instead, so check the status before you hit the button.

## A quick tour of Markdown

### Text and formatting

Emphasis is `*single asterisks*`, strong text is `**double asterisks**`, strikethrough is `~~two tildes~~`, and inline code uses backticks like `npm run urage-blog:publish`.

### Code blocks

Fenced blocks keep their indentation and can carry a language tag:

```bash
$env:URAGE_BLOG_USERNAME = "your-user"
$env:URAGE_BLOG_APP_PASSWORD = "your application password"
npm run urage-blog:publish -- "Post title" @post.md draft
```

### Lists, quotes, and rules

1. Numbered lists use `1.` markers.
2. Headings scale from `#` all the way down to `######`.
3. Block quotes start a line with `>`.

---

## Before you publish

- [ ] The title lives in the field above the editor, not only in a heading.
- [ ] Status matches your intent: draft, private, or public.
- [ ] A cover image URL is optional but makes the post stand out on the feed.
- [ ] Leaving the publication date empty publishes immediately.

Happy writing — replace this intro with your own story whenever you are ready.
