# AGENTS.md

## Project Purpose

Native Rust media similarity service with a React/Vite frontend. The backend indexes local image, GIF, video, and audio sources, writes thumbnails/uploads under local data directories, stores vectors in Qdrant, and serves the static frontend bundle built by `bun run build`.

## Authority boundaries

Machine-readable in `.repository.toml` (`[architecture]`); keep both lists identical. Check with `coding-tooling repository contract --root . --json`.

- Owns: `media-similarity/source-configuration`, `media-similarity/cross-media-indexing`, `media-similarity/similarity-search`, `media-similarity/index-persistence`, `media-similarity/search-ui`
- Adapts: `audio-analysis/audio-capabilities`, `visual-analysis/image-capabilities`, `visual-analysis/video-capabilities`, `nlp-stack/text-transcripts`, `moenarch-foundation/model-runtime`, `moenarch-foundation/vector-math`, `media-intelligence/multimodal-evidence`, `search-engine/metadata-index`
- Non-authoritative: `audio-analysis/audio-capabilities`, `visual-analysis/image-capabilities`, `visual-analysis/video-capabilities`, `nlp-stack/text-transcripts`, `moenarch-foundation/model-runtime`, `moenarch-foundation/vector-math`, `media-intelligence/multimodal-evidence`, `search-engine/metadata-index`

## Repository Map

- `backend/src/`: Rust Axum service, indexing, media decoding, pHash/vector search, Qdrant integration, and thumbnail/upload handling.
- `backend/src/app.rs`: Backend orchestration: settings, shared state, routes, static frontend serving, and Axum startup.
- `backend/src/workers/`: Rust worker modules for indexing, search, sources, media decoding/analysis, OCR, face/voice handling, thumbnails, and embeddings. These are modules inside the single backend process, not separate containers.
- `backend/tests/`: Rust integration tests.
- `frontend/`: React, TypeScript, Tailwind, and React Query frontend source.
- `frontend/dist/`: Vite build output served by the Rust backend. It is generated and ignored, not committed: run `bun run build` before serving the UI from the backend. With frontend serving enabled and no built bundle, the backend refuses to start.
- `tests/e2e/`: Playwright UI tests. API and thumbnail routes are mocked in the tests.
- `.github/workflows/verify.yml`: canonical CI for frontend format/build, Storybook, browser acceptance, Rust clippy/tests, and Qdrant integration smoke.
- `docker-compose.yml`: Local app, Qdrant, seed-data, and Rust test containers.

## Required Local Shape

- Use Bun for frontend commands. The lockfile is `bun.lock`.
- Registry dependencies are the distribution contract. Ordinary development needs no sibling checkouts (`.coding-tooling.source-deps.json` declares no standing patches). A task that deliberately changes a capability together with this application may add a task-scoped exact source override (see `docs/dependency-boundaries.md`), prepare that sibling checkout at its pinned revision and run `bash scripts/source-deps activate`, then remove the override when the migration lands. Missing local source is an error; do not add authenticated Git fallback.
- Do not publish crates or start a release train merely to make an unreleased capability available during implementation.
- Docker Compose is needed for `bun dev` and the full app stack.
- `ffmpeg` and `ffprobe` are required for video/audio runtime behavior.
- Playwright needs Chromium installed once with `bunx playwright install chromium`.

## Standard Commands

- Install frontend dependencies: `bun install`
- Activate exact capability source revisions: `bash scripts/source-deps activate`
- Inspect source mode: `bash scripts/source-deps status`
- Return to registry-only resolution: `bash scripts/source-deps deactivate`
- Start the development stack and Vite UI with hot reload: `bun dev`
- Start only Docker services used by the Vite dev server: `bun run dev:containers`
- Start the background API, static web UI, and Qdrant service stack: `bun run service:up`
- Stop the background service stack without deleting volumes: `bun run service:down`
- Inspect the background service stack: `bun run service:ps`
- Remove service containers, orphans, and disposable volumes: `bun run service:clean`
- Fast meaningful test suite: `bun run test`
- UI end-to-end tests: `bun run test:e2e`
- Static checks: `bun run lint`
- Frontend format check: `bun run format:check`
- Rust format check: `bun run format:check:rust`
- Write frontend formatting changes: `bun run format`
- Write Rust formatting changes: `bun run format:rust`
- Frontend production build into checked-in static assets: `bun run build`
- Rust binary build: `bun run build:rust`
- Full local verification: `bun run verify`
- Repo hygiene report: `bun run check:hygiene`

There is no safe release or publish script in this repo. The root package is private and the Rust crate has `publish = false`.

## Verification Notes

`bun run verify` runs the hygiene report, frontend format check, TypeScript/Rust static checks, Rust tests, Playwright tests, and frontend build. When current unpublished capability work is involved, activate source mode first. It may be slower than the fast Rust test command.

Source-mode verification in the local multi-repository workspace is valid implementation evidence. GitHub-hosted CI must not require private sibling-repository credentials merely to reproduce that workspace. Registry-only dependency verification is a separate distribution/release concern and must not force publication during feature work.

Always run `bun run lint` before finishing a job. If linting cannot be run, report the blocker in the final response.

CI intentionally keeps frontend and Rust jobs separate. Do not change existing `build` or `format:check` behavior without checking `.github/workflows/verify.yml`.

## Files Agents Should Not Edit Manually

- `bun.lock` and `backend/Cargo.lock`: update only through the package manager.
- `.cargo/config.toml`: generated source-mode state; never commit it.
- `frontend/dist/`, `node_modules/`, `backend/target/`, `data/`, `backend/data/`, `sample-images/`, `uploads/`, `thumbnails/`, `playwright-report/`, `test-results/`, and `benchmarks/results/`: local/generated directories that should stay ignored.
- `.env` and `.env.local`: local configuration. Keep `.env.example` checked in.

## Search And Orientation

- Prefer `rg --files` to list project files and `rg '<pattern>'` for text search.
- Use `git status --short` before edits and before final reporting.
- Use `bun run check:hygiene` when checkpoint noise or local generated files look suspicious.

## Expensive Or Stateful Commands

- `bun dev` starts Docker Compose and leaves containers running.
- `docker compose up --build -d` can rebuild the Rust app image.
- `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings` and `cargo test --manifest-path backend/Cargo.toml` exercise the active dependency mode.
- `bun run build` writes the ignored static frontend bundle under `frontend/dist`.
- Seed commands can download sample face images into `sample-images/`.

Python support and PyO3 extension packaging have been removed. Do not add Python package entrypoints or Python benchmark/test harnesses unless the project explicitly reintroduces them.

## Docker And Codex/T3 Cleanup

This project uses Docker services for local development or tests: `qdrant`.

Standard commands:

- `service:up`: start the persistent API, static web UI, and Qdrant service stack.
- `service:down`: stop the persistent service stack without deleting volumes.
- `service:clean`: remove compose services, orphans, and disposable volumes.
- `service:ps`: show service stack state.
- `services:up`: start Qdrant only for local development support.
- `services:down`: stop Qdrant without deleting volumes.
- `services:clean`: remove compose services, orphans, and disposable volumes.
- `services:ps`: show compose service state.
- `test:with-services`: run Docker-dependent tests through trap-based cleanup.
- `check:hygiene`: print git status, upstream/ahead-behind, and Docker state.

Codex/T3 rules:

- Run `git status --short` before editing and before the final response.
- Run `bun run lint` before the final response, and report any lint failures or blockers.
- Preserve unrelated dirty files; do not mix them into commits.
- Prefer `test:with-services` for tests that need Docker.
- Do not run raw `docker compose up` for tests unless you also add trap-based cleanup.
- Before finalizing Docker-sensitive work, run `services:ps` or `docker compose ps` and report remaining containers.
- Use `service:down` after background service sessions and `services:down` after Qdrant-only dev sessions. Use clean commands only when deleting disposable test data is acceptable.
- Format touched files only unless the task explicitly asks for a repo-wide format.

## Domain context

- Domain context: `docs/agents/domain.md`

## Shared conventions

`conventions.json` selects this repository's modules from
[`coding-agent-conventions`](https://github.com/moritzbrantner/coding-agent-conventions).
No copy is kept here: read the current rules that cover your change at the source,
or list them with `coding-tooling conventions resolve`. This file wins where they
conflict.
