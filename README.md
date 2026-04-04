# StreamVault

A minimal private video streaming service. Upload a video, get a shareable link, stream it in the browser.

See [ARCHITECTURE.md](./ARCHITECTURE.md) for design decisions and system overview.

## Prerequisites

- [Docker](https://docs.docker.com/get-docker/) & Docker Compose

## Running

```bash
cp .env.example .env
docker compose up --build
```

Open [http://localhost](http://localhost) in your browser.

| Service       | URL                          |
|---------------|------------------------------|
| Frontend      | http://localhost             |
| Backend API   | http://localhost:8080        |
| MinIO console | http://localhost:9001        |

> **Note:** On first run, you need to create the `streamvault` bucket in MinIO.
> Go to http://localhost:9001, log in with `minioadmin / minioadmin`, and create a bucket named `streamvault`.

## Development

```bash
docker compose -f docker-compose.dev.yml up --build
```

Frontend runs on [http://localhost:3000](http://localhost:3000) with hot reload. Backend uses `cargo-watch` for auto-recompile.
