# AGENTS.md

Media similarity search: a Rust service that indexes local folders and object stores into Qdrant, and
a React UI to search them. Setup, configuration, API and all commands are in `README.md`. The
project's terms are in `CONTEXT.md`, decisions in `docs/adr/`.

## Authority boundaries

Machine-readable in `.repository.toml` (`[architecture]`); keep both lists identical. Check with `coding-tooling repository contract --root . --json`.

- Owns: `media-similarity/source-configuration`, `media-similarity/cross-media-indexing`, `media-similarity/similarity-search`, `media-similarity/index-persistence`, `media-similarity/search-ui`
- Adapts: `audio-analysis/audio-capabilities`, `visual-analysis/image-capabilities`, `visual-analysis/video-capabilities`, `nlp-stack/text-transcripts`, `moenarch-foundation/model-runtime`, `moenarch-foundation/vector-math`, `media-intelligence/multimodal-evidence`, `search-engine/metadata-index`
- Non-authoritative: `audio-analysis/audio-capabilities`, `visual-analysis/image-capabilities`, `visual-analysis/video-capabilities`, `nlp-stack/text-transcripts`, `moenarch-foundation/model-runtime`, `moenarch-foundation/vector-math`, `media-intelligence/multimodal-evidence`, `search-engine/metadata-index`

## Where things go

Backend (`backend/src/`), one process:

- `config/`: the only place that reads the service's environment. A setting needs a default in
  `settings.rs`, a line in `env.rs`, `.env.example`, `docker-compose.yml` and the README table; a test
  checks the example file and Compose.
- `domain/`: data stored in Qdrant and returned by the API. It must not import capability crates
  (`bun run check:architecture`, `docs/dependency-boundaries.md`).
- `api/`: routes, request parsing and error mapping. `app/`: router, startup and shutdown.
- `storage/`: the `MediaVectorStore` trait, the Qdrant adapter and the optional metadata index.
- `workers/sources/`: reading local folders and object stores. `workers/indexer/`: planning, running
  and recording an index run, one file per media kind.
- `workers/media/`: the only adapters to the `moenarch-*` crates, FFmpeg, Poppler and Tesseract.
  Convert their types to our own here.
- `backend/tests/`: behaviour through the public API with a fake Qdrant.

Frontend (`frontend/src/`): `pages/` per route, `features/` for logic shared by pages, `api/` and
`types/` for the HTTP contract. `tests/e2e/` runs against mocked API routes.

`wasm/similarity/` is the browser-only showcase. Python is only used for repository scripts.

## Rules that are easy to break

- Stored data must stay readable: Qdrant payloads and vectors, the indexing ledger, workflows, smart
  albums and the voice registry. Every change to `workers/indexer/profile.rs` makes users reindex.
- A missing model must be visible to the user. Do not add a heuristic that silently replaces one.
- `frontend/dist/` is not committed. The backend refuses to start without it unless
  `FRONTEND_SERVING_ENABLED=false`.
- Capability crates come from the registry. For a change across repositories use a temporary source
  override (`docs/dependency-boundaries.md`), never commit `.cargo/config.toml`, and do not publish a
  crate only to unblock work here.
- Nothing here is released or published.

## Commands

- `bun install`, `bun dev` (starts Qdrant in Docker and leaves it running; stop with
  `bun run services:down`).
- Before pushing: `bun run format`, `bun run format:rust`, `bun run lint` and the tests of what you
  changed (`cargo test --manifest-path backend/Cargo.toml <filter>`, `bunx playwright test <file>`).
  CI runs the rest; `docs/ci-verification.md` says which job owns what.
- Tests that need Qdrant: `bun run test:with-services` or `bun run test:qdrant:smoke`. They stop what
  they started.
- `services:clean` and `service:clean` delete volumes.

## Shared conventions

`conventions.json` selects this repository's modules from
[`coding-agent-conventions`](https://github.com/moritzbrantner/coding-agent-conventions).
No copy is kept here: read the current rules that cover your change at the source,
or list them with `coding-tooling conventions resolve`. This file wins where they
conflict.
