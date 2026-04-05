import { PUBLIC_API_URL } from '$env/static/public';
import type {
  CompleteUploadResponse,
  InitiateUploadResponse,
  PartEtag,
  VideoListItem
} from '$lib/types/video';

export async function getVideos(): Promise<VideoListItem[]> {
  const res = await fetch(`${PUBLIC_API_URL}/api/videos`);
  if (!res.ok) throw new Error(`Failed to fetch videos: ${res.status}`);
  return res.json() as Promise<VideoListItem[]>;
}

const CHUNK_SIZE = 5 * 1024 * 1024;
const MAX_RETRIES = 2;
const CONCURRENCY = 5;

export async function initiateUpload(file: File): Promise<InitiateUploadResponse> {
  const partCount = Math.ceil(file.size / CHUNK_SIZE);
  const res = await fetch(`${PUBLIC_API_URL}/api/uploads/initiate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      filename: file.name,
      file_size: file.size,
      mime_type: file.type,
      part_count: partCount
    })
  });
  if (!res.ok) {
    const text = await res.text();
    throw new Error(`Upload initiation failed: ${res.status} ${text}`);
  }
  return res.json() as Promise<InitiateUploadResponse>;
}

export async function completeUpload(
  videoId: string,
  uploadId: string,
  parts: PartEtag[]
): Promise<CompleteUploadResponse> {
  const res = await fetch(`${PUBLIC_API_URL}/api/uploads/${videoId}/complete`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ upload_id: uploadId, parts })
  });
  if (!res.ok) {
    const text = await res.text();
    throw new Error(`Upload completion failed: ${res.status} ${text}`);
  }
  return res.json() as Promise<CompleteUploadResponse>;
}

export async function abortUpload(videoId: string, reason?: 'failed'): Promise<void> {
  const url = reason
    ? `${PUBLIC_API_URL}/api/uploads/${videoId}?reason=${reason}`
    : `${PUBLIC_API_URL}/api/uploads/${videoId}`;
  await fetch(url, { method: 'DELETE' });
}

export async function uploadPartWithRetry(
  url: string,
  chunk: Blob,
  partNumber: number,
  signal: AbortSignal
): Promise<string> {
  let lastError: Error | null = null;

  for (let attempt = 0; attempt <= MAX_RETRIES; attempt++) {
    try {
      const res = await fetch(url, { method: 'PUT', body: chunk, signal });
      if (!res.ok) {
        throw new Error(`Part ${partNumber} returned HTTP ${res.status}`);
      }

      const etag = (res.headers.get('ETag') ?? '').replace(/"/g, '');
      if (!etag) throw new Error(`Part ${partNumber}: missing ETag in response`);
      return etag;
    } catch (err) {
      if (signal.aborted) throw err;
      lastError = err instanceof Error ? err : new Error(String(err));
    }
  }

  throw lastError ?? new Error(`Part ${partNumber} upload failed after retries`);
}

export async function uploadFile(
  file: File,
  onProgress: (uploadedBytes: number) => void,
  signal: AbortSignal
): Promise<string> {
  const { video_id, upload_id, presigned_urls, share_id } = await initiateUpload(file);

  const totalParts = presigned_urls.length;
  const uploadedPerPart = new Array<number>(totalParts).fill(0);
  const parts: PartEtag[] = new Array(totalParts);

  let nextIndex = 0;

  async function worker(): Promise<void> {
    while (nextIndex < totalParts) {
      const index = nextIndex++;
      const url = presigned_urls[index];
      const start = index * CHUNK_SIZE;
      const end = Math.min(start + CHUNK_SIZE, file.size);
      const chunk = file.slice(start, end);

      const etag = await uploadPartWithRetry(url, chunk, index + 1, signal);

      parts[index] = { part_number: index + 1, etag };
      uploadedPerPart[index] = end - start;
      onProgress(uploadedPerPart.reduce((a, b) => a + b, 0));
    }
  }

  const workers: Promise<void>[] = [];
  for (let i = 0; i < Math.min(CONCURRENCY, totalParts); i++) {
    workers.push(worker());
  }

  try {
    await Promise.all(workers);
  } catch (err) {
    const reason = signal.aborted ? undefined : 'failed';
    await abortUpload(video_id, reason);
    throw err;
  }

  await completeUpload(video_id, upload_id, parts);

  return share_id;
}
