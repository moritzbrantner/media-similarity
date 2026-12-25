# Image Similarity Service

Native Rust image similarity search service with a React UI and Qdrant vector storage.

The service indexes configured media folders, generates thumbnails and perceptual hashes, then lets you upload a query image, video, audio file, or PDF through the web UI or HTTP API to find visually similar media and near duplicates. Animated GIFs are supported with sampled frame and motion-aware vector search. Uploaded videos are detected and split into scenes with the `moenarch-video-analysis-*` crates, then each scene is searched independently. Audio files are rendered to spectrogram images for indexing and search. PDFs are rendered page-by-page and indexed both as page records and whole-document summary records.

The backend is one Rust process; its workers are modules, not separate services. The frontend is a React, Vite and Tailwind app built with Bun.

## Features

- Rust backend using Axum for health, indexing, search, thumbnail, and static UI routes.
- Rust worker modules for indexing, source loading, media decoding/analysis, OCR, face/voice handling, thumbnails, and embeddings.
- Local folder indexing with deterministic media IDs.
- Qdrant REST integration for vector upsert and search.
- Model status and download jobs for visual, face, and audio transcription model roles.
- Explicit index deletion APIs for removing indexed records and generated thumbnails/uploads without deleting original source files.
- Persistent smart albums for browsing indexed media by saved metadata, OCR/transcript, identity, and corpus duplicate criteria without uploading a query file.
- Native image loading for JPEG, PNG, GIF, WebP, BMP, and TIFF.
- Uploaded video query support for MP4, MOV, M4V, WebM, MKV, and AVI when `ffmpeg`/`ffprobe` are available.
- Local source video indexing: videos in configured local source folders are cut into scenes and indexed as individual searchable scene records.
- Uploaded and local source audio support for MP3, WAV, FLAC, M4A, AAC, OGG, and Opus when `ffmpeg`/`ffprobe` are available.
- Uploaded and local source PDF support when Poppler `pdfinfo`, `pdftoppm`, and `pdftotext` are available.
- Audio tempo and bit-boundary metadata for indexed and uploaded audio, plus speech activity, transcripts and recognized voices when transcription is on.
- Scene detection and scene splitting through the Rust `video-analysis-core`, `video-analysis-detectors`, `video-analysis-ffmpeg`, and `video-analysis-split` crates.
- Native pHash generation, pHash Hamming distance, and thumbnail generation.
- Animation-aware GIF indexing and upload search using sampled frame content plus motion deltas.
- Deterministic normalized image-vector embedder in Rust.
- React UI built with Bun, TypeScript, React Query, Tailwind CSS, and oxfmt.
- Docker Compose setup with the Rust app, Qdrant, and default host media folder mounts.

MinIO/S3 object-store sources are supported through `minio://bucket/prefix` and `s3://bucket/prefix` source specs. `video://` and camera source URI parsing is retained, but those source backends are currently reported as unavailable by the Rust service. Local video files inside configured local source folders are indexed as scene records, and local audio files are indexed as spectrogram records.

## One-Command Showcase

From a fresh clone, after `bun install`, run:

```bash
bun run showcase
```

The command first checks the prerequisites: Bun, Cargo (Rust toolchain), `ffmpeg`,
`ffprobe`, `curl` and a Compose command (`docker compose`, `podman compose` or
`podman-compose`). For every missing tool it prints `missing: <tool>` and a
`hint:` line with install instructions, then exits non-zero before building
anything. Missing Poppler PDF tools only produce a `warn:` line.

It then builds the backend, downloads the lightweight sample corpus into
`sample-images/showcase` when it is missing, starts Qdrant through the detected
Compose command, and runs the backend plus the Vite UI with the model roles
(CLIP visual embeddings, faces, transcription, OCR) switched off, so no model
downloads are needed. It indexes the sample corpus, runs a sample query for a file
name and prints the lines below. Searching with an uploaded file needs the visual
model: download and enable it in the Models panel, then index again.

```txt
sample query: files named "wikimedia-example", as a smart album rule in the UI (...)
showcase ready: http://127.0.0.1:5173
```

Showcase state lives in `.dev-data/showcase` and the Qdrant collection
`media_similarity_showcase`, so it does not touch the `bun dev` data in
`.dev-data/app`. The command needs ports 8000 and 5173 free (stop `bun dev`
first). Under rootless Podman the Compose services run as container root, which maps
to your user, so `.dev-data` stays writable. Press Ctrl-C to stop it; it stops the backend, the UI and the Qdrant
container if it started that container.

Seams for scripting:

- `bash scripts/showcase.sh --check-prereqs` only runs the prerequisite check.
- `bash scripts/showcase.sh --seed-only` indexes and verifies the sample corpus
  through an already running backend (`SHOWCASE_API_URL`, default
  `http://127.0.0.1:8000`; `SHOWCASE_SAMPLE_DIR`, default
  `sample-images/showcase`; `SHOWCASE_WAIT_SECONDS`, default 180).

## Quick Start

1. Copy the environment file:

   ```bash
   cp .env.example .env
   ```

2. Optionally edit `.env` to point the default media mounts at your local folders:

   ```env
   HOST_PICTURES_DIR=/absolute/path/to/your/pictures
   HOST_VIDEO_DIR=/absolute/path/to/your/videos
   HOST_AUDIO_DIR=/absolute/path/to/your/audio
   ```

   Docker Compose mounts those host folders read-only at `/media/pictures`, `/media/videos`, and `/media/audio`. The checked-in `config/media-sources.txt` file lists those container paths, one source per line.

3. Install frontend dependencies:

   ```bash
   bun install
   ```

4. Start the background service stack:

   ```bash
   bun run service:up
   ```

5. Open the service-mode UI:

   ```txt
   http://localhost:5173
   ```

   `bun run service:up` starts the Rust API, static web UI, and Qdrant in detached Docker Compose containers. The UI is available at `http://localhost:5173`, and the direct API is available at `http://localhost:8000`. The UI, backend, and Qdrant ports are published on localhost only by default.

6. Click **Index configured sources**, then upload a query image, video, audio file, or PDF and search. Local sources continue to be watched recursively after startup; supported file creates, updates, renames, and removals are folded into incremental indexing jobs by default.

For frontend development with Vite hot reload, run:

```bash
bun dev
```

This starts Qdrant through Docker Compose, runs the Rust API locally with `cargo run`, then serves the React app through Vite at `http://localhost:5173`.

## Sample Corpus And Showcase Data

The repository includes a manifest-driven sample corpus for tests and demos. The
manifest lives at `tests/fixtures/sample-corpus/manifest.json`; downloaded media
is written to the ignored `sample-images/showcase` directory so large public
media does not churn the repository.

Validate the corpus contract:

```bash
bun run sample:check
```

Download the showcase corpus:

```bash
bun run sample:download
```

The downloader fetches popular public sample media:

- Wikimedia Commons `Example.jpg` for static image search.
- Wikimedia Commons rotating Earth GIF for animation-aware GIF search.
- Wikimedia Commons `Example.ogg` for audio search.
- Blender Foundation Big Buck Bunny MP4 for video scene search.
- W3C WAI dummy PDF for PDF page and document search.

It also creates exact-match query copies under `sample-images/showcase/queries`
and writes `sample-images/showcase/ATTRIBUTION.md` with source pages, license
labels, and attribution text.

To run the sample-corpus tests:

```bash
bun run test:sample
```

By default, the end-to-end showcase test looks for
`sample-images/showcase`. To test a corpus generated elsewhere, set
`SAMPLE_CORPUS_DIR`:

```bash
SAMPLE_CORPUS_DIR=/tmp/image-sim-sample-corpus bun run test:sample
```

To try the corpus in the UI, set a local source to the generated source folder,
start the app, index, then upload matching files from the generated query
folder:

```env
HOST_PICTURES_DIR=./sample-images/showcase/sources
HOST_VIDEO_DIR=./sample-images/showcase/sources
HOST_AUDIO_DIR=./sample-images/showcase/sources
```

For Docker Compose, use absolute host paths in `.env` if relative paths do not
mount as expected.

For a guided local demo check, run:

```bash
bun run showcase:check
```

The command validates local prerequisites, checks the sample-corpus manifest,
prints the absolute `.env` values for the showcase source directory, and points
you at the generated query files. It does not edit `.env`.

Download the showcase media with:

```bash
bun run showcase:download
```

After applying the printed `.env` values, start the regular development stack
with:

```bash
bun run showcase:dev
```

## API

### Health

```bash
curl http://localhost:8000/api/health
curl http://localhost:8000/api/ready
```

`/api/health` is a cheap liveness check. `/api/ready` verifies operational
dependencies such as Qdrant, writable data directories, configured sources, and
optional media tools.

### Index Configured Sources

```bash
curl -X POST http://localhost:8000/api/index
```

### Search With Uploaded Image, Video, Audio, Or PDF

```bash
curl -X POST "http://localhost:8000/api/search?limit=12" \
  -F "file=@/path/to/query.jpg"
```

The response includes:

- `vector_score`: Qdrant similarity score from vector search.
- `hash_distance`: pHash Hamming distance from the query media poster frame.
- `near_duplicate`: `true` when `hash_distance <= DUPLICATE_HASH_DISTANCE`.
- `thumbnail_url`: URL for the generated thumbnail served by the backend.
- `animated_thumbnail_url`: URL for generated animated GIF previews when the result is an animated GIF.
- `query_media_kind`: `static_image`, `animated_gif`, `video`, `audio`, or `pdf`.
- `scenes`: per-scene search groups for video uploads and per-bit search groups for audio uploads, including time bounds. Video scenes also include frame bounds and a `clip_url` for the generated scene MP4.
- PDF upload responses use `scenes` with `scene_kind: "pdf_page"` and page metadata so each query page can be inspected independently.
- Matched source video scenes include `full_video_url`, `scene_clip_url`, and `scene_start_seconds`/`scene_end_seconds` so clients can open the source video at the matching time window.
- Matched source audio records include `full_audio_url` and `scene_start_seconds`/`scene_end_seconds` so clients can play the matched audio bit.
- Matched source audio records include `audio_analysis` with `speech_status` (`not_requested` while transcription is off), `speech_detected`, `speech_ratio`, `speech_segments`, `audio_segments`, `recognized_voices`, `tempo_bpm`, `tempo_confidence`, and `tempo_onset_count`.
- Audio upload responses include `query_audio_analysis` with the same analysis shape for the query audio.

Search accepts server-side metadata filters as query parameters:

- `source_type`, `media_kind`, `name_query`, `camera_query`, `keyword_query`, and `person_id`.
- `has_gps=all|yes|no`, `near_duplicate=all|only|exclude`, and `orientation=all|landscape|portrait|square`.
- `min_width`, `max_width`, `min_height`, `max_height`, `min_size_bytes`, `max_size_bytes`.
- `modified_from`, `modified_to`, `captured_from`, and `captured_to` as Unix timestamps in seconds.

GIF vector search uses sampled frame content plus frame-to-frame motion deltas. `query_phash`, `hash_distance`, and `near_duplicate` remain based on the representative poster frame so the duplicate contract stays compatible with static images.

### Smart Albums

Smart albums are saved server-side album definitions stored in `SMART_ALBUMS_FILE`. They browse indexed media directly without an uploaded query.

```bash
curl http://localhost:8000/api/smart-albums
curl -X POST http://localhost:8000/api/smart-albums \
  -H 'Content-Type: application/json' \
  -d '{"name":"PDF invoices","description":null,"criteria":{"media_kind":"pdf_page","text_query":"invoice","duplicate_status":"all"},"sort":"modified_newest","limit":60}'
curl 'http://localhost:8000/api/smart-albums/<album-id>/results?offset=0&limit=60'
```

Album `duplicate_status=only|exclude` uses corpus-wide pHash duplicate groups computed with `DUPLICATE_HASH_DISTANCE`. This is separate from `/api/search` `near_duplicate`, which is relative to the uploaded query media.

### Model Status

```bash
curl http://localhost:8000/api/models
curl -X POST http://localhost:8000/api/models/visual_embedding/download \
  -H 'Content-Type: application/json' \
  -d '{"model": null}'
```

Model roles are `visual_embedding`, `face_detection`, `face_embedding`, and `audio_transcription`. The service delegates model specs, bundle storage, and native runtime adapters to the versioned `moenarch-*` capability crates declared in `backend/Cargo.toml`.

Default-enabled model roles are advertised capabilities for local readiness. If `/api/ready` reports a required model as missing, download it from the Models panel or use the role-specific `/api/models/<role>/download` endpoint shown above. Audio transcription is disabled by default, so its missing ASR bundle does not block readiness until transcription is enabled.

### Delete From Index

```bash
curl -X DELETE http://localhost:8000/api/indexed-media/<media-id>
curl -X DELETE 'http://localhost:8000/api/indexed-sources?source_uri=/media/pictures'
```

Deletion removes Qdrant media/face points and generated files under `THUMBNAIL_DIR` and `UPLOAD_DIR`. It does not delete original source files.

### Safe Reset And Reindex

Docker Compose mounts the configured source media folders read-only. The app should treat your original media and user-authored configuration as protected data; index records and generated files are rebuildable.

Generated local state lives in these places by default:

- Qdrant vectors: `${QDRANT_DATA_DIR:-./.dev-data/qdrant}`
- Qdrant snapshots: `${QDRANT_SNAPSHOTS_DIR:-./.dev-data/qdrant-snapshots}`
- App data, including thumbnails, uploads, model bundles, smart albums, workflows, voice registry, source config, and indexing ledger: `${APP_DATA_DIR:-./.dev-data/app}`

For a safe generated-state reset:

```bash
bun run service:down
rm -rf ./.dev-data/qdrant ./.dev-data/qdrant-snapshots ./.dev-data/app
bun run service:up
curl -X POST http://localhost:8000/api/index
```

Use this only when it is acceptable to rebuild the index and generated artifacts from the configured sources. If you have edited smart albums, workflows, recognized voice labels, or source configuration in the UI, copy those JSON/config files out of `APP_DATA_DIR` before deleting it.

#### Updates That Reindex

Some updates change what indexing stores. The next index run then processes every item again; nothing has to be deleted, and the old records stay searchable until they are replaced. The changes so far, newest first:

- Index profile 12: speech in audio and video now comes from the Whisper model. Before, any sound above a loudness threshold was stored as speech. Without `AUDIO_TRANSCRIPTION_ENABLED=true`, speech is reported as switched off and no voices are recognized.
- Index profile 11: a missing or failing face model or Tesseract now fails the item. Before, media was stored as if it had no faces or no text. Install Tesseract and download the face models, or set `OCR_ENABLED=false` or `FACE_ANALYSIS_ENABLED=false`.
- Index profile 10: media is no longer stored with colour vectors in the place of the visual model. Items that were indexed that way get real vectors, or are reported as failed while the model does not work.
- Index profile 9: `VECTOR_SIZE`, `VISUAL_EMBEDDING_BATCH_SIZE`, `FACE_MIN_CLUSTER_IMAGES`, `AUDIO_TRANSCRIPTION_THREADS`, `AUDIO_TRANSCRIPTION_COMPUTE_TYPE` and `AUDIO_TRANSCRIPTION_PROVIDER` are gone. They had no effect on results. Delete them from `.env`; values that are still set are ignored.

For a disposable all-media readiness check against the showcase corpus:

```bash
bun run showcase:download
bun run test:service:sample-smoke
```

The sample smoke starts a temporary Docker service stack, downloads any missing required model bundles through the API, indexes `sample-images/showcase/sources`, searches one query for each supported media kind, checks generated artifact URLs, and removes the temporary data when it exits.

Video query search and source video indexing use the Rust scene detection crates with the content detector defaults from the `vanalyze` CLI. The service writes per-scene MP4 clips under `UPLOAD_DIR`, samples scene frames according to `VIDEO_FRAME_STRIDE` and `VIDEO_MAX_FRAMES`, and searches/indexes each scene independently. The Rust crates are sufficient for this workflow, but their command-backed FFmpeg runtime requires `ffmpeg` and `ffprobe` on `PATH`.

Audio query search and source audio indexing use FFmpeg to render deterministic spectrogram images, then reuse the same thumbnail, pHash, and vector search pipeline as image media. Audio duration metadata is read with `ffprobe`. Tempo uses onset detection plus BPM estimation over mono 16 kHz PCM extracted with FFmpeg, and audio bit boundaries are guessed from speech spans, onsets, and maximum bit duration. Recognized voices are looked up in the parts with speech and stored in a persistent spectral speaker registry; this is a deterministic baseline suitable for matching recurring voices, not a biometric identity guarantee.

Speech in audio and video is transcribed with a managed Whisper bundle when `AUDIO_TRANSCRIPTION_ENABLED` is on. The times of the transcript are also the speech activity, and an empty transcript means that no speech was found. Without transcription, speech is reported as switched off, the transcript fields stay empty and no voices are recognized.

PDF query search and source PDF indexing use Poppler commands. Each source PDF creates one `pdf_document` summary record plus one `pdf_page` record for each rendered page up to `PDF_MAX_PAGES`. PDF text search combines embedded text from `pdftotext` with OCR over rendered pages. The rendered page images reuse the same thumbnail, pHash, and vector search pipeline as other visual media.

#### When A Model Fails

A model or tool that is switched on has to work. If it is missing, breaks or takes too long, the item is reported as failed in the job, with the stage, the model and the reason, and nothing of it is stored. The other items are still indexed. The next run tries the failed items again. A stage that is switched off is skipped and is not a failure.

## Configuration

Copy `.env.example` to `.env` and change what you need. Docker Compose, `bun dev` and a direct run
all read it, and Compose forwards every setting to the API container. Switches accept `true`/`false`,
`yes`/`no`, `on`/`off` or `1`/`0`. An empty value means the default. The service refuses to start on a
value it cannot read and names the variable.

Paths under `/app/data` and `/app/config` are the ones inside the container. A direct run uses `data/`
and `config/` below the working directory, and `bun dev` uses `.dev-data/app`.

| Variable | Default | Purpose |
| --- | --- | --- |
| `HOST_PICTURES_DIR` | `${HOME}/Pictures` | Host pictures folder mounted into the app container. |
| `HOST_VIDEO_DIR` | `${HOME}/Videos` | Host video folder mounted into the app container. |
| `HOST_AUDIO_DIR` | `${HOME}/Music` | Host audio folder mounted into the app container. |
| `APP_DATA_DIR` | `./.dev-data/app` | Host folder for the service's own data. |
| `QDRANT_DATA_DIR`, `QDRANT_SNAPSHOTS_DIR` | `./.dev-data/qdrant`, `./.dev-data/qdrant-snapshots` | Host folders for Qdrant's data and snapshots. |
| `HOST_UID`, `HOST_GID` | `1000` | User and group the containers run as. `bun run service:up` passes yours. |
| `MEDIA_SOURCES_FILE` | `/app/data/media-sources.txt` | Writable source list file read by the Rust service when `IMAGE_SOURCES` is empty. In Docker this persists UI edits in the app data volume. |
| `MEDIA_SOURCES_SEED_FILE` | `/app/config/media-sources.txt` | Optional read-only seed source list used when `MEDIA_SOURCES_FILE` does not exist. |
| `SOURCE_IMAGE_DIR` | `/images` | Legacy fallback path scanned only when `IMAGE_SOURCES` is empty and no media sources file is available. |
| `IMAGE_SOURCES` | empty | Optional source list override. When set, this takes precedence over `MEDIA_SOURCES_FILE`. Use a JSON array, comma-separated list, semicolon-separated list, or newline-separated list. |
| `STARTUP_INDEXING_ENABLED` | `false` | Queue an indexing job at service startup. Keep disabled unless required models are already cached. |
| `SOURCE_WATCHING_ENABLED` | `true` | Watch configured local media sources recursively and queue incremental indexing when supported files change. |
| `SOURCE_WATCHING_DEBOUNCE_MS` | `1500` | Quiet period used to coalesce filesystem events before an incremental watcher indexing job is queued. |
| `MINIO_ENDPOINT` | empty | MinIO/S3-compatible endpoint for `minio://` sources. Include a scheme or pair with `MINIO_SECURE`. |
| `MINIO_ACCESS_KEY` | empty | Access key for `minio://` sources. |
| `MINIO_SECRET_KEY` | empty | Secret key for `minio://` sources. |
| `MINIO_SECURE` | `true` | Use HTTPS for MinIO endpoints without an explicit scheme. |
| `S3_ENDPOINT` | empty | Optional custom endpoint for `s3://` sources. Leave empty for AWS S3 defaults. |
| `S3_ACCESS_KEY_ID` | empty | Optional access key for `s3://` sources. AWS environment credentials remain supported by the object-store client. |
| `S3_SECRET_ACCESS_KEY` | empty | Optional secret key for `s3://` sources. |
| `S3_REGION` | `us-east-1` | Region for `s3://` sources. |
| `S3_ALLOW_HTTP` | `false` | Allow HTTP custom S3 endpoints. |
| `QDRANT_URL` | `http://qdrant:6333` | Qdrant URL, `http` or `https`. `bun dev` uses `http://127.0.0.1:6333`. |
| `QDRANT_COLLECTION` | `image_similarity` | Qdrant collection name. |
| `QDRANT_REQUEST_TIMEOUT_MS` | `30000` | Total timeout for each Qdrant HTTP request. |
| `QDRANT_CONNECT_TIMEOUT_MS` | `2000` | Timeout for establishing a Qdrant HTTP connection. |
| `QDRANT_RETRY_ATTEMPTS` | `2` | Additional retry attempts for transient Qdrant HTTP failures. |
| `QDRANT_RETRY_BACKOFF_MS` | `100` | Initial retry backoff for transient Qdrant HTTP failures. |
| `METADATA_FILTER_PROVIDER` | `existing` | `search-engine` narrows metadata filters through a local index before Qdrant. |
| `METADATA_INDEX_DIR` | `/app/data/metadata-index` | Directory of that index. |
| `API_PORT` | `8000` | Host port for the Docker Compose Rust API service. |
| `WEB_PORT` | `5173` | Host port for the Docker Compose static web UI service. Use a different value if Vite is already using 5173. |
| `BIND_ADDR` | `127.0.0.1:8000` | IP address and port for direct non-Docker backend runs. Keep the default for local-only use. |
| `CONTAINER_BIND_ADDR` | `0.0.0.0:8000` | Address used inside the API container. The port mapping and the web proxy expect port 8000. |
| `FRONTEND_SERVING_ENABLED` | `true` | Serve the built frontend from the backend in direct runs. Docker Compose always turns this off because the web container serves it. |
| `FRONTEND_DIST_DIR` | `frontend/dist` | Directory of the built frontend. `STATIC_DIR` is the older name and still works. |
| `CLIP_MODEL_NAME` | `sentence-transformers/clip-ViT-B-32` | Model name reported for the visual embedding. The model itself comes from the managed bundle. |
| `VISUAL_EMBEDDING_ENABLED` | `true` | Compare media by appearance with the CLIP model. When off, media is indexed without a visual vector and searching with an uploaded file reports that the stage is switched off; text, filters and albums keep working. |
| `VISUAL_EMBEDDING_BACKEND` | `onnx` | `onnx` is the only value; the service refuses to start on another one. |
| `VISUAL_EMBEDDING_MODEL_PATH`, `VISUAL_EMBEDDING_PREPROCESSOR_PATH` | `data/models/visual/…` | Model files used when no managed bundle is downloaded. |
| `VISUAL_EMBEDDING_VECTOR_SIZE` | `512` | Size of the `visual` vector in Qdrant; must match the model. |
| `FACE_ANALYSIS_ENABLED` | `true` | Detect faces and group them into people. While this is on, both face models have to work; otherwise items are reported as failed. |
| `FACE_DETECTION_MODEL_PATH`, `FACE_EMBEDDING_MODEL_PATH` | `data/models/faces/…` | Model files used when no managed bundle is downloaded. |
| `FACE_EMBEDDING_VECTOR_SIZE` | `512` | Size of the `face` vector in Qdrant; must match the model. |
| `FACE_DETECTION_MIN_CONFIDENCE` | `0.75` | Detections below this confidence are dropped. |
| `FACE_CLUSTER_THRESHOLD` | `0.38` | Largest cosine distance at which two faces count as the same person. |
| `FACE_MAX_FRAMES_PER_MEDIA` | `8` | Frames per media item that are searched for faces. |
| `OCR_ENABLED` | `true` | Read text in images, video frames and PDF pages. While this is on, Tesseract has to work: items whose text cannot be read are reported as failed. |
| `OCR_COMMAND` | `tesseract` | Tesseract executable. |
| `OCR_LANGUAGE` | `eng` | Tesseract language, such as `deu` or `eng+deu`. |
| `OCR_MAX_FRAMES` | `4` | Frames per media item that are read. |
| `THUMBNAIL_DIR` | `/app/data/thumbnails` | Generated thumbnail storage. |
| `UPLOAD_DIR` | `/app/data/uploads` | Uploaded files, scene clips and cached source objects. |
| `IMAGE_EXTENSIONS` | `.jpg,.jpeg,.png,.webp,.bmp,.tif,.tiff,.gif` | File extensions to index. |
| `AUDIO_EXTENSIONS` | `.mp3,.wav,.flac,.m4a,.aac,.ogg,.opus` | Audio file extensions to index. |
| `PDF_EXTENSIONS` | `.pdf` | PDF file extensions to index. |
| `PDF_RENDER_DPI` | `144` | DPI used when rendering PDF pages with Poppler. |
| `PDF_MAX_PAGES` | `100` | Maximum pages indexed per PDF. |
| `PDF_SUMMARY_PAGES` | `8` | Maximum rendered pages sampled into the document summary vector. |
| `AUDIO_TRANSCRIPTION_ENABLED` | `false` | Transcribe speech in audio and video with a managed Whisper bundle. Also decides where there is speech, and is needed to recognize voices. |
| `AUDIO_TRANSCRIPTION_MODEL_ID` | `openai/whisper-large-v3-turbo` | Hugging Face id of the model. `AUDIO_TRANSCRIPTION_MODEL` is still read as an older name in direct runs. |
| `AUDIO_TRANSCRIPTION_LANGUAGE` | `en` | Spoken language. |
| `AUDIO_TRANSCRIPTION_DEVICE` | `auto` | `auto`, `cpu` or `cuda`. |
| `AUDIO_TRANSCRIPTION_BATCH_CHUNKS`, `AUDIO_TRANSCRIPTION_MAX_BATCH_SIZE` | `true`, `4` | Transcribe several chunks at once, and how many. |
| `AUDIO_TRANSCRIPTION_AUTO_DOWNLOAD` | `false` | Let the runtime fetch missing files. The model bundle itself has to be downloaded first, from the Models panel or `/api/models`. |
| `VOICE_REGISTRY_PATH` | `/app/data/recognized-voices.json` | Persistent speaker registry used to recognize recurring voices across audio files. Needs `AUDIO_TRANSCRIPTION_ENABLED`. |
| `SMART_ALBUMS_FILE` | `/app/data/smart-albums.json` | Persistent smart album definitions used by the Albums UI and `/api/smart-albums` endpoints. |
| `MODEL_BUNDLE_DIR` | `/app/data/models/bundles` | Local model bundle directory used by the capability crates' model stores. |
| `MODEL_HF_CACHE_DIR` | `/app/data/models/hf-cache` | Optional Hugging Face cache directory for model downloads. |
| `MODEL_HF_TOKEN` | empty | Optional Hugging Face token forwarded to model downloads. |
| `DEFAULT_SEARCH_LIMIT` | `12` | Default result count. |
| `DUPLICATE_HASH_DISTANCE` | `8` | Max pHash distance for near-duplicate flag. |
| `MAX_UPLOAD_MB` | `20` | Maximum uploaded query image, video, or audio size. |
| `VIDEO_FRAME_STRIDE` | `30` | Frame stride used when sampling uploaded video scenes for search. |
| `VIDEO_MAX_FRAMES` | empty | Optional maximum sampled frames per uploaded video scene. Falls back to `GIF_SAMPLE_FRAMES` when unset. |
| `GIF_SAMPLE_FRAMES` | `16` | Maximum sampled GIF frames used for vector generation. |
| `GIF_MAX_DECODE_FRAMES` | `512` | Maximum GIF frames decoded before deterministic truncation. |
| `GIF_PREVIEW_FRAMES` | `16` | Maximum frames written to generated animated GIF previews. |
| `GIF_DEFAULT_FRAME_DELAY_MS` | `100` | Delay used when a GIF frame delay is zero or missing. |
| `GIF_MOTION_WEIGHT` | `0.2` | Blend weight for motion deltas in animation-aware GIF vectors. |
| `SAMPLE_FACE_HOST_DIR` | `./sample-images` | Host folder used only when the optional seed profile is run. |
| `SAMPLE_FACE_DATA_DIR` | `/seed/local` | Container path where the optional seed job writes local sample images. |
| `SAMPLE_FACE_COUNT` | `150` | Number of example people images to download. |
| `SAMPLE_FACE_URL` | `https://thispersondoesnotexist.com/` | JPEG source used by the seed job. |
| `SAMPLE_FACE_DELAY_MS` | `1000` | Delay between download attempts, to avoid duplicate cached responses. |
| `SAMPLE_FACE_MAX_ATTEMPTS` | `750` | Maximum attempts allowed while collecting unique images. |
| `SAMPLE_FACE_CLEAR_GENERATED` | `true` | Remove prior generated `person-*.jpg` and legacy `dummy-*` files before seeding. |

## Source Examples

By default, source folders are configured in `config/media-sources.txt`:

```txt
# Local media folders indexed by default.
/media/pictures
/media/videos
/media/audio
```

The file uses a small `.gitignore`-style convention: blank lines and lines starting with `#` are ignored. Each remaining line is a local path or supported source URI. Local paths may use `~`, `$VAR`, or `${VAR}` expansion. The indexer scans configured image, video, audio, and PDF extensions under each listed folder.

Object-store sources use AWS S3-compatible listing and object fetches:

```txt
minio://media-bucket/photos
s3://archive-bucket/family/2024
```

Remote objects are downloaded into an ephemeral cache under `UPLOAD_DIR/source-cache` while they are decoded by the existing image, FFmpeg, and Poppler pipelines. The cache entry is removed after each object is indexed; generated thumbnails and clips still live under the configured data directories.

`IMAGE_SOURCES` still accepts multiple local source paths and overrides the file when set. Local folder support remains backward compatible with `SOURCE_IMAGE_DIR`.

```env
IMAGE_SOURCES='["local:///images", "/more-images"]'
```

Unsupported source types are surfaced in the index response as skipped sources instead of crashing the index run.

## Development Workflow

### Setup

Install the frontend dependencies:

```bash
bun install
```

Rust service builds and tests resolve the versioned `moenarch-*` capability crates from crates.io; no sibling checkout is needed. A task that deliberately changes a capability together with this app can use an exact source override (`bash scripts/source-deps activate`, see `docs/dependency-boundaries.md`).

Install Playwright Chromium once before running UI end-to-end tests:

```bash
bunx playwright install chromium
```

### Daily Development

Start the full local app stack and the Vite frontend:

```bash
bun dev
```

This runs Qdrant through Docker Compose, starts the Rust API locally with `cargo run`, then starts Vite with hot reload. Use this lighter command when only the container dependency needs to be refreshed:

```bash
bun run dev:containers
```

Start the background service mode when you want the static web UI served by Docker Compose instead of Vite:

```bash
bun run service:up
```

Background service mode runs the Rust API, static web UI, and Qdrant in detached containers. Open `http://localhost:5173` for the UI or `http://localhost:8000` for the direct API. Stop it without deleting persistent data volumes:

```bash
bun run service:down
```

Inspect or fully clean the background service stack with:

```bash
bun run service:ps
bun run service:clean
```

`bun run service:clean` removes containers, orphans, and volumes, so use it only when disposable local data can be deleted.

Run the service-mode smoke check when changing Docker Compose, web proxying, or service startup behavior:

```bash
bun run test:service:smoke
```

The smoke check validates `docker compose config`, starts `api`, `web`, and `qdrant` with trap-based cleanup for services it starts, then checks the web UI at `http://127.0.0.1:${WEB_PORT:-5173}`, proxied backend health at `http://127.0.0.1:${WEB_PORT:-5173}/api/health`, and direct backend health at `http://127.0.0.1:${API_PORT:-8000}/api/health`. It stops only containers it started and keeps persisted app and Qdrant data. Use disposable temporary data directories with:

```bash
bun run test:service:smoke -- --disposable
```

### Project Commands

| Command | Purpose |
| --- | --- |
| `bun run test` | Fast meaningful test path: Rust test suite. |
| `bun run test:e2e` | Playwright UI tests with mocked API responses. |
| `bun run test:perf` | Unlighthouse performance audit against the built frontend bundle. |
| `bun run test:service:smoke` | Docker Compose service-mode smoke check for the web UI, proxied API health, and direct API health. |
| `bun run test:service:sample-smoke` | Disposable Docker service-mode smoke check that indexes and searches every sample-corpus media kind. |
| `bun run lint` | TypeScript check, Rust format check, and Clippy with warnings denied. |
| `bun run format:check` | Frontend formatting check. |
| `bun run format:check:rust` | Rust formatting check. |
| `bun run format` | Write frontend formatting changes. |
| `bun run format:rust` | Write Rust formatting changes. |
| `bun run build` | Build the frontend into `frontend/dist`. |
| `bun run build:rust` | Build Rust service binaries. |
| `bun run check:hygiene` | Report dirty status, upstream state, and ignored/generated directory issues. |
| `bun dev` | Start Qdrant, the local Cargo API, and Vite with hot reload. |
| `bun run dev:containers` | Start only Qdrant for local development. |
| `bun run service:up` | Start the background API, static web UI, and Qdrant service stack. |
| `bun run service:down` | Stop background services without deleting persistent data volumes. |
| `bun run service:ps` | Inspect background service state. |
| `bun run service:clean` | Remove service containers, orphans, and disposable volumes. |
| `bun run services:up`, `services:down`, `services:ps` | Start, stop or inspect Qdrant only. |
| `bun run test:with-services` | Run the tests with Qdrant and stop it afterwards. |
| `bun run test:qdrant:smoke` | Qdrant integration test against a real Qdrant. |
| `bun run check:architecture` | Check that the domain does not import capability crates. |
| `bun run sample:check` | Validate the internet sample-corpus manifest. |
| `bun run sample:download` | Download showcase sample media into `sample-images/showcase`. |
| `bun run test:sample` | Run sample-corpus tests. |
| `bun run verify` | Full local confidence check. |

`frontend/dist` is generated Vite output and is not committed. Run `bun run build` before the Rust service serves the UI (`FRONTEND_SERVING_ENABLED`, on by default). Without a built bundle, the service refuses to start with instructions. `bun dev` uses Vite instead, and the Docker image builds the bundle itself.

### Full Verification

Run this before handing off larger changes:

```bash
bun run verify
```

The verification command runs the hygiene report, frontend format check, TypeScript/Rust static checks, Rust tests, Playwright tests, the frontend build, and the Unlighthouse performance audit. It requires Playwright Chromium.

### Release Notes

This repository does not currently have a release or publish command. The frontend package is private and the Rust crate has `publish = false`. Use the existing Docker build when a runtime image is needed:

```bash
docker build -t image-similarity-service .
```

### Troubleshooting

- If Rust commands cannot resolve `moenarch-*` capability crates, check crates.io access; if source mode is active (`bash scripts/source-deps status`), confirm the pinned sibling checkouts exist or run `bash scripts/source-deps deactivate`.
- If `bun run test:e2e` fails before opening the UI, run `bunx playwright install chromium`.
- If video or audio indexing fails locally, confirm `ffmpeg` and `ffprobe` are installed and on `PATH`.
- If `git status --short` is noisy, run `bun run check:hygiene` and confirm local generated directories are ignored.

## Running Parts Separately

Run the backend without `bun dev`, against a Qdrant that is already up:

```bash
QDRANT_URL=http://localhost:6333 \
MEDIA_SOURCES_FILE=config/media-sources.txt \
cargo run --manifest-path backend/Cargo.toml --bin image-similarity-service
```

Run the Rust tests inside Docker Compose:

```bash
docker compose --profile test run --rm test
```

Download sample people images, directly or as a Compose job:

```bash
cargo run --manifest-path backend/Cargo.toml --bin seed_dummy_data
docker compose --profile seed run --rm seed-data
```

The Vite dev server proxies `/api`, `/thumbnails`, and `/uploads` to the port in `BIND_ADDR`, so
browser-facing URLs stay root-relative. Compose publishes all ports on `127.0.0.1` only. The service
has no user authentication, so expose it to other machines deliberately, with an override compose file.

## Notes

- Re-running indexing upserts local images by deterministic ID based on absolute image path.
- If an image file changes at the same path, run indexing again to refresh its vector, pHash, metadata, and thumbnail.
- There are no users or authentication.
