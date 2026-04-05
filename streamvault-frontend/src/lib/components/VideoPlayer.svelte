<script lang="ts">
	import { onMount, onDestroy, tick } from 'svelte';
	import { PUBLIC_API_URL } from '$env/static/public';
	import type { VideoResponse } from '$lib/types/video';
	import { Card, CardContent, CardHeader, CardTitle } from '$lib/components/ui/card';

	let { shareId }: { shareId: string } = $props();

	type ViewState =
		| { phase: 'loading' }
		| { phase: 'error'; message: string }
		| { phase: 'loaded'; video: VideoResponse };

	let viewState: ViewState = $state({ phase: 'loading' });
	let videoEl: HTMLVideoElement | undefined = $state();
	let hlsInstance: import('hls.js').default | null = null;
	let pollInterval: ReturnType<typeof setInterval> | null = null;

	async function loadVideo() {
		try {
			const res = await fetch(`${PUBLIC_API_URL}/api/videos/${shareId}`);
			if (res.status === 404) {
				viewState = { phase: 'error', message: 'Video not found.' };
				return;
			}
			if (!res.ok) {
				viewState = { phase: 'error', message: `Failed to load video (${res.status}).` };
				return;
			}
			const video: VideoResponse = await res.json();
			viewState = { phase: 'loaded', video };
		} catch {
			viewState = { phase: 'error', message: 'Could not reach the server.' };
		}
	}

	async function initHls(streamingUrl: string) {
		const Hls = (await import('hls.js')).default;
		if (!videoEl) return;

		if (Hls.isSupported()) {
			const hls = new Hls();
			hlsInstance = hls;
			hls.on(Hls.Events.ERROR, (_, data) => {
				if (data.fatal) {
					viewState = { phase: 'error', message: 'Playback failed. Please try refreshing.' };
					hls.destroy();
				}
			});
			hls.loadSource(streamingUrl);
			hls.attachMedia(videoEl);
		} else if (videoEl.canPlayType('application/vnd.apple.mpegurl')) {
			videoEl.src = streamingUrl;
		}
	}

	function startPolling() {
		pollInterval = setInterval(async () => {
			try {
				const res = await fetch(`${PUBLIC_API_URL}/api/videos/${shareId}`);
				if (!res.ok) return;
				const video: VideoResponse = await res.json();

				if (video.status === 'processing') return;

				clearInterval(pollInterval!);
				pollInterval = null;
				viewState = { phase: 'loaded', video };

				if (video.status === 'ready' && video.streaming_url) {
					await tick(); // wait for Svelte to render the <video> element before attaching hls.js
					await initHls(video.streaming_url);
				}
			} catch {
				// network blip — keep polling
			}
		}, 5000);
	}

	onDestroy(() => {
		hlsInstance?.destroy();
		if (pollInterval) clearInterval(pollInterval);
	});

	onMount(async () => {
		await loadVideo();

		if (viewState.phase !== 'loaded') return;
		const video = viewState.video;

		if (video.status === 'processing') {
			startPolling();
			return;
		}

		if (video.status !== 'ready' || !video.streaming_url) return;

		await initHls(video.streaming_url);
	});
</script>

<Card>
	{#if viewState.phase === 'loaded' && viewState.video.filename}
		<CardHeader>
			<CardTitle class="truncate">{viewState.video.filename}</CardTitle>
		</CardHeader>
	{/if}
	<CardContent class="p-4 space-y-4">
		{#if viewState.phase === 'loading'}
			<p class="text-muted-foreground text-sm">Loading...</p>

		{:else if viewState.phase === 'error'}
			<p class="text-destructive text-sm">{viewState.message}</p>

		{:else if viewState.video.status === 'uploading'}
			<p class="text-muted-foreground text-sm">This video is still uploading. Please check back shortly.</p>

		{:else if viewState.video.status === 'failed'}
			<p class="text-destructive text-sm">Transcoding failed for this video.</p>

		{:else if viewState.video.status === 'processing'}
			<p class="text-muted-foreground text-sm">Video is still being processed. Playing raw file in the meantime.</p>
			{#if viewState.video.streaming_url}
				<video controls class="w-full rounded-md bg-black" src={viewState.video.streaming_url}>
					<track kind="captions" />
					Your browser does not support the video tag.
				</video>
			{:else}
				<p class="text-muted-foreground text-sm">No playback URL available yet.</p>
			{/if}

		{:else if viewState.video.status === 'ready'}
			<video bind:this={videoEl} controls class="w-full rounded-md bg-black">
				<track kind="captions" />
				Your browser does not support the video tag.
			</video>
		{/if}
	</CardContent>
</Card>
