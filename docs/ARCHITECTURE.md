# Architecture Document: StreamVault

## System Overview

A minimal private video streaming service where users can anonymously upload videos (up to 1GB), receive a shareable link, and stream playback through the browser.

```
┌──────────┐       ┌───────────────┐       ┌───────────────┐
│  Svelte  │──────▶│   Axum API    │──────▶│   MinIO (S3)  │
│ Frontend │◀──────│    Server     │◀──────│    Storage    │
└──────────┘       └───────┬───────┘       └───────────────┘
                           │
                   ┌───────┴────────┐
                   │     MySQL      │
                   │   (metadata)   │
                   └───────┬────────┘
                           │
                   ┌───────┴────────┐
                   │    FFmpeg      │
                   │  (background   │
                   │   transcode)   │
                   └────────────────┘
```

## Tech Stack

| Layer       | Choice                | Justification                                                                                                                     |
|-------------|-----------------------|-----------------------------------------------------------------------------------------------------------------------------------|
| Backend     | Rust + Axum           | Preferred stack. Axum is async-native, built on Tokio.                                                                            |
| Frontend    | SvelteKit             | Preferred stack. Lightweight, simple routing.                                                                                     |
| Database    | MySQL                 | Reliable, supports concurrent access from multiple backend instances for horizontal scaling. Aligns with existing infrastructure. |
| Storage     | MinIO (S3-compatible) | S3 API for production portability (AWS S3 / Cloudflare R2). Runs locally via Docker for development.                              |
| Transcoding | FFmpeg (subprocess)   | Industry standard. Done in a subprocess, simpler and more debuggable than Rust bindings.                                          |
| Playback    | hls.js                | Browser-side HLS player. Widely supported, handles adaptive bitrate.                                                              |

## Core Data Flow

### 1. Upload

```
User selects file
  → Frontend validates file size (max 1GB) and MIME type
  → Frontend calls backend to initiate upload
  → Backend validates MIME type (video/mp4, video/webm, video/quicktime, etc.)
  → Backend enforces 1GB file size limit
  → MIME type validation is performed on both client and server, but server-side validation is the source of truth to prevent spoofing
  → Backend creates a DB record:
      id:         UUID
      share_id:   nanoid (short, URL-friendly)
      status:     "uploading"
      mime_type:  original MIME type
      created_at: timestamp
  → Backend initiates S3 multipart upload, returns upload_id + presigned URLs
  → Frontend uploads chunks directly to MinIO/S3
      - 5 MB chunk size (S3 minimum part size)
      - 5 concurrent upload workers
      - Each part retried up to 2 times on failure
      - If the user cancels, frontend calls DELETE /api/uploads/{id} → status set to "cancelled"
      - If retries are exhausted, frontend calls DELETE /api/uploads/{id}?reason=failed → status set to "failed"
  → Frontend notifies backend on completion
  → Backend completes S3 multipart upload
  → Backend updates DB: status → "processing"
  → Backend spawns background transcode task
  → Video is IMMEDIATELY streamable (raw file served from S3)
```

**Why S3 multipart upload?**

- S3 handles chunking, retry, and resume natively (no custom chunking logic needed)
- Backend never buffers the full file in memory (memory-safe for 1GB uploads)
- Works identically with local MinIO and production AWS S3
- Frontend uploads directly to S3 via presigned URLs, offloading bandwidth from the API server

**Presigned URL handling**: The backend maintains two S3 clients, one for internal operations (using the Docker-internal MinIO endpoint) and a separate presign client configured with `S3_PUBLIC_URL` (the browser-reachable endpoint). Presigning is local math with no network call; it bakes the endpoint URL into the output string, so the presign client must use a hostname the browser can reach. Upload presigned URLs expire after 1 hour; download/streaming URLs expire after 6 hours.

### 2. Transcoding (Background)

```
Upload complete
  → Backend downloads original file from S3 to temp directory
  → FFmpeg transcodes to HLS (10-minute timeout to prevent hanging processes):
      - Output: .m3u8 playlist + .ts segments
      - Fast preset (-preset ultrafast) to minimize time-to-stream
      - Single quality level (keeps it simple and fast)
  → HLS segments are uploaded concurrently to S3 (5 parallel uploads)
      - Content-Type set per file: application/vnd.apple.mpegurl for .m3u8, video/MP2T for .ts
  → Backend updates DB: status → "ready"
  → Temp files are cleaned up
```

**Why shell out to FFmpeg instead of using a Rust library?**

- FFmpeg is battle-tested for every video format and edge case
- A subprocess is easier to debug, log, and timeout than an in-process library
- Decoupling transcoding from the server process means a crash in FFmpeg doesn't take down the API

### 3. Streaming / Playback

```
Viewer opens /watch/{share_id}
  → Frontend requests video metadata from backend
  → Backend looks up share_id in DB

  If status == "ready" (HLS available):
    → Frontend initializes hls.js
    → hls.js fetches .m3u8 via backend manifest proxy (/api/videos/{share_id}/manifest)
    → Backend downloads .m3u8 from S3, rewrites segment lines with fresh presigned URLs
    → hls.js streams .ts segments progressively via those presigned URLs

  If status == "processing" (still transcoding):
    → Frontend falls back to <video src="..."> with presigned raw file URL
    → User can watch immediately, just without the segmented HLS format
    → Frontend polls backend every 2 seconds until status changes to "ready", then switches to HLS
```

The system uses presigned URLs for direct S3 access in order to reduce backend load and enable Cloudflare CDN caching. A proxy approach is possible but was avoided due to increased latency and bandwidth costs, the API server should not be in the data path for video content.

The one exception is the HLS manifest: the backend acts as a manifest proxy that downloads the `.m3u8` from S3, rewrites each segment line with a fresh presigned URL, and returns the modified playlist to the client. This is necessary because `.m3u8` playlists reference segment files by relative path, those paths need to become presigned S3 URLs for the browser to fetch them directly. The manifest itself is small (a few KB), so proxying it has negligible cost compared to the alternative of rewriting the manifest at transcode time (which would bake in expiring URLs).

**Why HLS?**

- Segment-based: pairs naturally with S3 (each .ts segment is a small file, easy to cache/CDN)
- Progressive playback: User doesn't wait for the full file to buffer
- Supported in all modern browsers via hls.js
- Enables adaptive bitrate streaming if multiple quality levels are added later

## Database Schema

```sql
CREATE TABLE videos (
    id          CHAR(36) PRIMARY KEY,
    share_id    VARCHAR(12) UNIQUE NOT NULL,               -- short, URL-friendly ID (nanoid)
    status      VARCHAR(20) NOT NULL DEFAULT 'uploading',  -- uploading | processing | ready | failed | cancelled
    filename    VARCHAR(255),
    file_size   BIGINT,
    mime_type   VARCHAR(100),
    upload_id   VARCHAR(255),                              -- S3 multipart upload ID (for completing the upload)
    s3_raw_key  VARCHAR(500),                              -- path to original file in S3
    s3_hls_key  VARCHAR(500),                              -- path to HLS playlist in S3 (null until ready)
    created_at  TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    updated_at  TIMESTAMP DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP
);

CREATE INDEX idx_videos_share_id ON videos(share_id);
```

## S3 Bucket Layout

```
videos/
  {video_id}/
    raw/
      {original_filename}   -- uploaded file (preserves original name)
    hls/
      index.m3u8            -- HLS manifest
      segment_000.ts        -- HLS segments
      segment_001.ts
      ...
```

## API Endpoints

| Method | Path                                 | Description                                                                                           |
|--------|--------------------------------------|-------------------------------------------------------------------------------------------------------|
| GET    | /health                              | Health check (returns "ok" if healthy)                                                                |
| POST   | /api/uploads/initiate                | Create DB record, start S3 multipart                                                                  |
| POST   | /api/uploads/{id}/complete           | Finalize upload, trigger transcode                                                                    |
| DELETE | /api/uploads/{id}                    | Abort in-progress multipart upload; sets status to "cancelled" (default) or "failed" (?reason=failed) |
| GET    | /api/videos                          | List recent uploads (newest 50, excluding in-progress uploads)                                        |
| GET    | /api/videos/{share_id}               | Get video metadata + presigned streaming URLs                                                         |
| GET    | /api/videos/{share_id}/manifest      | HLS manifest proxy, rewrites segment URLs with presigned S3 URLs                                      |

## Key Design Decisions

### Time-to-Stream Optimization

The system uses a **dual-mode playback** strategy:

1. **Immediate**: As soon as upload completes, the raw file is streamable. Zero processing delay.
2. **Optimized**: Background transcoding produces HLS. Once ready, playback switches to the optimized format.

This means time-to-stream equals upload time. The only way to do better would be transcoding chunks as they arrive, but that adds a lot of coordination complexity (partial segment management, chunk ordering, mid-stream error recovery) for minimal gain when the raw file is already watchable.

### Why MySQL?

MySQL was chosen to align with the existing stack. It also fits well here since metadata, processing state, and concurrency need to be reliably managed across multiple instances.

- Multiple backend instances can connect to the same database (horizontal scaling)
- Row-level locking (InnoDB) handles concurrent status updates safely
- Runs easily in Docker alongside MinIO
- Production-grade from day one, meaning no migration needed if the system scales

### Horizontal Scaling Strategy

The architecture is designed so each layer can scale independently. The diagram below shows the target production topology:

```
                  ┌────────────┐
                  │ Cloudflare │       ← would cache HLS segments at the edge
                  └─────┬──────┘
                        │
              ┌─────────┴─────────┐
              │   Load Balancer   │
              └──┬──────┬──────┬──┘
                 │      │      │
              ┌──┴──┐┌──┴──┐┌──┴──┐
              │ API ││ API ││ API │    ← stateless, scale horizontally
              └──┬──┘└──┬──┘└──┬──┘
                 │      │      │
              ┌──┴──────┴──────┴──┐
              │       MySQL       │    ← single source of truth
              └───────────────────┘
                        │
            ┌───────────┴────────────┐
            │ AWS S3 / Cloudflare R2 │ ← object storage scales independently
            └────────────────────────┘
```

**Current implementation**: transcoding runs as a `tokio::spawn` task inside the API process. This means running multiple API instances today would risk duplicate transcode jobs for the same video. The next step before horizontal scaling is viable is moving transcoding to a dedicated job queue (e.g., Redis/RabbitMQ), so workers are separate from API servers and only one worker claims each job.

- **API servers**: Stateless, just add more behind a load balancer
- **Storage**: S3/R2 scales infinitely, HLS segments are static files well-suited for CDN caching at the edge
- **Transcoding**: Move to a job queue (Redis/RabbitMQ) so workers scale independently of API servers
- **Database**: MySQL handles concurrent connections well, add read replicas if needed

### Cost Efficiency

- MinIO/S3 locally; AWS S3 or Cloudflare R2 in production. Storage is relatively inexpensive, pay only for what you store. R2 has zero egress fees, making it especially cost-effective for video streaming.
- HLS segments are static files, well-suited for CDN caching (serve once, cache at the edge everywhere)
- HLS segment duration (~4 seconds) is chosen to balance startup latency and request overhead
- Transcode workers can scale to zero when idle (no uploads = no compute cost)
- No always-on GPU instances; FFmpeg runs on CPU with `-preset ultrafast`

## Failure Handling & Reliability

- **Upload cancelled**: If the user explicitly cancels, the frontend calls `DELETE /api/uploads/{id}` which aborts the S3 multipart upload and sets the video status to `cancelled`. If chunk retries are exhausted (a network/system failure, not user intent), the frontend calls `DELETE /api/uploads/{id}?reason=failed` and the status is set to `failed` instead, keeping the two failure modes semantically distinct. As a safety net for cases where the browser crashes before the abort call is made (e.g. tab closed mid-upload), a bucket lifecycle policy or periodic cleanup job should be configured in production to purge stale incomplete multipart uploads.
- **Transcoding failure**: If FFmpeg exits with a non-zero code or times out, the DB status is set to "failed". Users still have access to the raw file in the meantime. In production, the system would retry up to N times with exponential backoff before giving up.
- **Partial HLS generation**: If transcoding fails after some segments are written, the incomplete HLS output is deleted from S3. The system falls back to serving the raw file rather than a broken playlist.
- **Idempotent `/complete` endpoint**: The complete endpoint is idempotent, calling it multiple times for the same upload ID is safe. This handles network retries and frontend re-submissions without creating duplicate transcode jobs.
- **S3 unavailability**: Upload and streaming failures due to S3 downtime return clear error responses. The system does not attempt to queue uploads in memory, the frontend can retry.

## Observability

Currently implemented: structured JSON logging via `tracing-subscriber` with video ID context on key events (upload initiated, transcode started/finished/failed), and FFmpeg stderr captured on failure for debugging. In production, this would be extended with:

- **Request ID middleware**: Attach a unique request ID to every log line for end-to-end tracing.
- **Key metrics**: Upload duration, upload size distribution, transcode duration, transcode success/failure rate, time-to-stream (upload complete → first playback request).
- **Alerting**: Persistent failures (same video failing multiple retries) trigger alerts.

## Known Limitations / Future Work

- **No authentication**: Any user with the share link can view the video. Adding auth (JWT, session-based) is a next step.
- **Single quality level**: Currently transcodes to one HLS quality. Adaptive bitrate (multiple renditions) would improve playback on varying network speeds.
- **No upload resume in UI**: S3 multipart supports resumable uploads, but the frontend doesn't persist upload state across page reloads yet.
- **Transcode queue is in-process**: For production, transcoding should be moved to a separate worker pool with a proper job queue. If the server restarts while a video is transcoding, the task is lost and the video stays stuck in `"processing"` permanently with no automatic recovery.
- **No video thumbnails**: Could generate poster frames via FFmpeg during transcoding.
- **No rate limiting or abuse prevention**: Anonymous uploads without limits could be abused.
