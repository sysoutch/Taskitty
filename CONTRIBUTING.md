# Contributing

Thanks for your interest in Taskitty. It is an alpha project, so please open an
issue to discuss larger changes before starting on them.

## Getting started

You need Rust (stable), Node.js 20+, the `wasm32-unknown-unknown` target and
[Trunk](https://trunkrs.dev/).

```bash
npm ci
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
npm run css && npm run wasm && npm run dist-css
cargo test --workspace
npm run dev:browser
```

`npm run dev:browser` serves the app on http://localhost:3000 without Tauri, and
`npm run dev:desktop` runs the desktop app. Stop running app and API processes
before a release build, or replacing the executables fails.


## Before you open a pull request

- Run the checks above; CI runs the same ones.
- Keep changes small and focused, and add tests for behaviour changes.
- Never commit secrets, `.env` files, keystores, database snapshots, or a local
  `taskitty.json`.
- Changes touching authentication, networking, uploads, shared workspaces or
  storage should explain their security impact.

By contributing you agree that your work is released under the MIT licence.
