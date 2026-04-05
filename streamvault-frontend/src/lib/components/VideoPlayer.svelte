<script lang="ts">
	import { onMount, onDestroy } from 'svelte';
	import { PUBLIC_API_URL } from '$env/static/public';
	import type { VideoResponse } from '$lib/types/video';
	import { Card, CardContent, CardHeader, CardTitle } from '$lib/components/ui/card';
	import { Button } from '$lib/components/ui/button';

	let { shareId }: { shareId: string } = $props();

	type ViewState =
		| { phase: 'loading' }
		| { phase: 'error'; message: string }
		| { phase: 'loaded'; video: VideoResponse };

	let viewState: ViewState = $state({ phase: 'loading' });
	let videoEl: HTMLVideoElement | undefined = $state();
	let hlsInstance: import('hls.js').default | null = null;
	let pollInterval: ReturnType<typeof setInterval> | null = null;
	let hlsReady: { url: string } | null = $state(null); // set when HLS becomes available during processing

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
		if (!videoEl) return;

		hlsInstance?.destroy();
		hlsInstance = null;

		const Hls = (await import('hls.js')).default;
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

	async function handleSwitchToHls(url: string) {
		hlsReady = null;
		await initHls(url);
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

				// Don't auto-switch — show a banner so the user can choose when to switch
				if (video.status === 'ready' && video.streaming_url) {
					hlsReady = { url: video.streaming_url };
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

		if (video.status === 'processing' && video.streaming_url && videoEl) {
			videoEl.src = video.streaming_url;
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

		{:else if viewState.video.status === 'cancelled'}
			<p class="text-muted-foreground text-sm">This upload was cancelled.</p>

		{:else if viewState.video.status === 'processing' || viewState.video.status === 'ready'}
			{#if viewState.video.status === 'processing'}
				<p class="text-muted-foreground text-sm">Video is still being processed. Playing raw file in the meantime.</p>
			{/if}
			{#if hlsReady}
				<div class="flex items-center justify-between rounded-md border px-3 py-2 text-sm">
					<span class="text-muted-foreground">Optimized version is ready.</span>
					<Button variant="outline" size="sm" onclick={() => handleSwitchToHls(hlsReady!.url)}>
						Switch to HLS
					</Button>
				</div>
			{/if}
			<video bind:this={videoEl} controls class="w-full rounded-md bg-black">
				<track kind="captions" />
				Your browser does not support the video tag.
			</video>
		{/if}
	</CardContent>
</Card>
