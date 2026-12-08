# Tayori

[![CI](https://github.com/mehdiAberkane/tayori/actions/workflows/ci.yml/badge.svg)](https://github.com/mehdiAberkane/tayori/actions/workflows/ci.yml)

**Tayori** (便り, « des nouvelles ») est une application de bureau qui rassemble en un seul endroit les sites d'actualité que l'on suit et les présente comme un fil de lecture. Tout reste en local.

Construite avec Tauri 2, React, TypeScript et Vite.

## Développement

Prérequis : Node.js 24+, Rust stable et les [prérequis Tauri](https://tauri.app/start/prerequisites/).

```bash
npm ci
npm run tauri dev
```

Vérifications : `npm run build`, `npm run lint`, `npm test`, puis dans `src-tauri/` : `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
