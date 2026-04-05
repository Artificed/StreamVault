import { describe, it, expect, vi, beforeEach } from 'vitest';
import { getVideos, initiateUpload, completeUpload, uploadPartWithRetry, abortUpload, uploadFile } from './api';

const CHUNK_SIZE = 5 * 1024 * 1024; // must match api.ts

beforeEach(() => {
  vi.restoreAllMocks();
});

describe('getVideos', () => {
  it('returns parsed video list on success', async () => {
    const mockVideos = [{ video_id: 'abc', share_id: 'xyz', status: 'ready', filename: 'test.mp4', created_at: '2024-01-01T00:00:00Z' }];
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(mockVideos)
    }));

    const result = await getVideos();
    expect(result).toEqual(mockVideos);
  });

  it('throws on non-ok response', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 500 }));
    await expect(getVideos()).rejects.toThrow('500');
  });
});

describe('initiateUpload', () => {
  it('calculates part_count correctly for a 12MB file', async () => {
    const mockResponse = { video_id: 'v1', share_id: 's1', upload_id: 'u1', presigned_urls: ['url1', 'url2', 'url3'] };
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, json: () => Promise.resolve(mockResponse) });
    vi.stubGlobal('fetch', fetchMock);

    const file = new File([new ArrayBuffer(12 * 1024 * 1024)], 'video.mp4', { type: 'video/mp4' });
    await initiateUpload(file);

    const body = JSON.parse(fetchMock.mock.calls[0][1].body);
    expect(body.part_count).toBe(Math.ceil((12 * 1024 * 1024) / CHUNK_SIZE)); // 3
  });

  it('calculates part_count = 1 for a file smaller than one chunk', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, json: () => Promise.resolve({ video_id: 'v1', share_id: 's1', upload_id: 'u1', presigned_urls: ['url1'] }) });
    vi.stubGlobal('fetch', fetchMock);

    const file = new File([new ArrayBuffer(1 * 1024 * 1024)], 'small.mp4', { type: 'video/mp4' });
    await initiateUpload(file);

    const body = JSON.parse(fetchMock.mock.calls[0][1].body);
    expect(body.part_count).toBe(1);
  });

  it('sends correct filename and mime_type', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, json: () => Promise.resolve({ video_id: 'v1', share_id: 's1', upload_id: 'u1', presigned_urls: ['url1'] }) });
    vi.stubGlobal('fetch', fetchMock);

    const file = new File([new ArrayBuffer(1024)], 'my-video.mp4', { type: 'video/mp4' });
    await initiateUpload(file);

    const body = JSON.parse(fetchMock.mock.calls[0][1].body);
    expect(body.filename).toBe('my-video.mp4');
    expect(body.mime_type).toBe('video/mp4');
  });

  it('throws on non-ok response', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 400, text: () => Promise.resolve('bad request') }));
    const file = new File([new ArrayBuffer(1024)], 'video.mp4', { type: 'video/mp4' });
    await expect(initiateUpload(file)).rejects.toThrow('400');
  });
});

describe('completeUpload', () => {
  it('sends correct payload shape', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, json: () => Promise.resolve({ video_id: 'v1', share_id: 's1', status: 'processing' }) });
    vi.stubGlobal('fetch', fetchMock);

    await completeUpload('v1', 'u1', [{ part_number: 1, etag: 'abc123' }]);

    const [url, options] = fetchMock.mock.calls[0];
    expect(url).toContain('/v1/complete');
    const body = JSON.parse(options.body);
    expect(body.upload_id).toBe('u1');
    expect(body.parts).toEqual([{ part_number: 1, etag: 'abc123' }]);
  });
});

describe('abortUpload', () => {
  it('sends DELETE to the correct endpoint', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });
    vi.stubGlobal('fetch', fetchMock);

    await abortUpload('video-123');

    expect(fetchMock).toHaveBeenCalledWith(
      expect.stringContaining('/api/uploads/video-123'),
      expect.objectContaining({ method: 'DELETE' })
    );
  });
});

describe('uploadFile', () => {
  function makeInitiateResponse() {
    return {
      video_id: 'v1',
      share_id: 's1',
      upload_id: 'u1',
      presigned_urls: ['https://s3/part1']
    };
  }

  it('calls abortUpload when a chunk upload fails', async () => {
    let callCount = 0;
    vi.stubGlobal('fetch', vi.fn().mockImplementation((url: string, opts?: RequestInit) => {
      callCount++;
      // First call: initiateUpload
      if (typeof url === 'string' && url.includes('/initiate')) {
        return Promise.resolve({ ok: true, json: () => Promise.resolve(makeInitiateResponse()) });
      }
      // S3 part upload: always fail
      if (opts?.method === 'PUT') {
        return Promise.resolve({ ok: false, status: 500 });
      }
      // abortUpload DELETE
      if (opts?.method === 'DELETE') {
        return Promise.resolve({ ok: true });
      }
      return Promise.resolve({ ok: true });
    }));

    const file = new File([new ArrayBuffer(1024)], 'video.mp4', { type: 'video/mp4' });
    const signal = new AbortController().signal;

    await expect(uploadFile(file, () => {}, signal)).rejects.toThrow();

    const calls: Array<[string, RequestInit | undefined]> = (fetch as ReturnType<typeof vi.fn>).mock.calls;
    const abortCall = calls.find(([, opts]) => opts?.method === 'DELETE');
    expect(abortCall).toBeDefined();
    expect(abortCall![0]).toContain('/api/uploads/v1');
  });

  it('calls abortUpload when upload is cancelled via AbortSignal', async () => {
    const controller = new AbortController();

    vi.stubGlobal('fetch', vi.fn().mockImplementation((url: string, opts?: RequestInit) => {
      if (typeof url === 'string' && url.includes('/initiate')) {
        return Promise.resolve({ ok: true, json: () => Promise.resolve(makeInitiateResponse()) });
      }
      if (opts?.method === 'PUT') {
        controller.abort();
        return Promise.reject(new DOMException('Aborted', 'AbortError'));
      }
      if (opts?.method === 'DELETE') {
        return Promise.resolve({ ok: true });
      }
      return Promise.resolve({ ok: true });
    }));

    const file = new File([new ArrayBuffer(1024)], 'video.mp4', { type: 'video/mp4' });

    await expect(uploadFile(file, () => {}, controller.signal)).rejects.toThrow();

    const calls: Array<[string, RequestInit | undefined]> = (fetch as ReturnType<typeof vi.fn>).mock.calls;
    const abortCall = calls.find(([, opts]) => opts?.method === 'DELETE');
    expect(abortCall).toBeDefined();
    expect(abortCall![0]).toContain('/api/uploads/v1');
  });
});

describe('uploadPartWithRetry', () => {
  it('returns stripped ETag on success', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({
      ok: true,
      headers: { get: (h: string) => h === 'ETag' ? '"abc123"' : null }
    }));

    const signal = new AbortController().signal;
    const etag = await uploadPartWithRetry('https://s3/url', new Blob(['data']), 1, signal);
    expect(etag).toBe('abc123'); // quotes stripped
  });

  it('retries on failure and succeeds on third attempt', async () => {
    let calls = 0;
    vi.stubGlobal('fetch', vi.fn().mockImplementation(() => {
      calls++;
      if (calls < 3) return Promise.resolve({ ok: false, status: 500 });
      return Promise.resolve({ ok: true, headers: { get: () => '"etag"' } });
    }));

    const signal = new AbortController().signal;
    const etag = await uploadPartWithRetry('https://s3/url', new Blob(['data']), 1, signal);
    expect(etag).toBe('etag');
    expect(calls).toBe(3);
  });

  it('throws after all retries are exhausted', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 500 }));

    const signal = new AbortController().signal;
    await expect(
      uploadPartWithRetry('https://s3/url', new Blob(['data']), 1, signal)
    ).rejects.toThrow();
  });

  it('does not retry when AbortSignal is aborted', async () => {
    const controller = new AbortController();
    controller.abort();

    const fetchMock = vi.fn().mockRejectedValue(new DOMException('Aborted', 'AbortError'));
    vi.stubGlobal('fetch', fetchMock);

    await expect(
      uploadPartWithRetry('https://s3/url', new Blob(['data']), 1, controller.signal)
    ).rejects.toThrow();
    expect(fetchMock).toHaveBeenCalledTimes(1); // no retries
  });
});
