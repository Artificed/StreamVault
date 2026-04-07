# StreamVault

A minimal private video streaming service. Upload a video, get a shareable link, stream it in the browser.

See [ARCHITECTURE.md](./docs/ARCHITECTURE.md) for design decisions and system overview.

## Demo

<a href="https://www.youtube.com/watch?v=LRICpnO8W-M"><img src="https://img.youtube.com/vi/LRICpnO8W-M/maxresdefault.jpg" width="1000" /></a>

## Screenshots

<img src="./docs/images/upload.png" width="1000" />
<img src="./docs/images/watch.png" width="1000" />

## Prerequisites

- [Docker](https://docs.docker.com/get-docker/) & Docker Compose

## Running

```bash
cp .env.example .env
docker compose up --build -d
```

Open [http://localhost](http://localhost) in your browser.

| Service       | URL                          |
|---------------|------------------------------|
| Frontend      | <http://localhost>             |
| Backend API   | <http://localhost:8080>        |
| MinIO console | <http://localhost:9001>        |

## Development

```bash
docker compose -f docker-compose.dev.yml up --build -d
```

Frontend runs on [http://localhost:3000](http://localhost:3000) with hot reload. Backend uses `cargo-watch` for auto-recompile.

## Testing

### Backend unit tests

No infrastructure required.

```bash
cd streamvault-backend
cargo test
```

### Backend integration tests

Requires MySQL and MinIO running:

```bash
docker compose -f docker-compose.dev.yml up -d mysql minio minio-init
cd streamvault-backend
cargo test --test api_tests
```

### Frontend unit tests

```bash
cd streamvault-frontend
npm test
```

## Linting

### Backend

```bash
cd streamvault-backend
cargo fmt --check && cargo clippy -- -D warnings
```

### Frontend

```bash
cd streamvault-frontend
npm run lint
npx svelte-check
```
