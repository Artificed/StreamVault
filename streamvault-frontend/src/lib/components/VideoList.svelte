<script lang="ts">
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { getVideos } from '$lib/services/api';
	import type { VideoListItem } from '$lib/types/video';
	import { Card, CardContent, CardHeader, CardTitle } from '$lib/components/ui/card';

	let { refreshKey = 0 }: { refreshKey?: number } = $props();

	type LoadState =
		| { phase: 'loading' }
		| { phase: 'error' }
		| { phase: 'done'; videos: VideoListItem[] };

	let state: LoadState = $state({ phase: 'loading' });

	async function load() {
		state = { phase: 'loading' };
		try {
			const videos = await getVideos();
			state = { phase: 'done', videos };
		} catch {
			state = { phase: 'error' };
		}
	}

	let pollInterval: ReturnType<typeof setInterval> | null = null;

	function startPolling() {
		if (pollInterval) return;
		pollInterval = setInterval(async () => {
			const videos = await getVideos().catch(() => null);
			if (!videos) return;
			state = { phase: 'done', videos };
			if (!videos.some((v) => v.status === 'processing')) {
				stopPolling();
			}
		}, 2000);
	}

	function stopPolling() {
		if (pollInterval) {
			clearInterval(pollInterval);
			pollInterval = null;
		}
	}

	onMount(() => {
		load();
		return stopPolling;
	});

	$effect(() => {
		if (refreshKey > 0) load();
	});

	$effect(() => {
		if (state.phase === 'done' && state.videos.some((v) => v.status === 'processing')) {
			startPolling();
		}
	});

	function formatDate(iso: string): string {
		const diff = Date.now() - new Date(iso).getTime();
		const minutes = Math.floor(diff / 60_000);
		if (minutes < 1) return 'just now';
		if (minutes < 60) return `${minutes}m ago`;
		const hours = Math.floor(minutes / 60);
		if (hours < 24) return `${hours}h ago`;
		return `${Math.floor(hours / 24)}d ago`;
	}

	const statusStyles: Record<VideoListItem['status'], string> = {
		processing: 'text-yellow-600',
		ready: 'text-green-600',
		failed: 'text-destructive',
		cancelled: 'text-muted-foreground'
	};
</script>

<Card class="w-full">
	<CardHeader>
		<CardTitle>Recent Uploads</CardTitle>
	</CardHeader>
	<CardContent>
		{#if state.phase === 'loading'}
			<p class="text-sm text-muted-foreground">Loading...</p>
		{:else if state.phase === 'error'}
			<p class="text-sm text-destructive">Could not load videos.</p>
		{:else if state.videos.length === 0}
			<p class="text-sm text-muted-foreground">No videos yet.</p>
		{:else}
			<ul class="divide-y">
				{#each state.videos as video (video.video_id)}
					<li class="flex items-center justify-between gap-4 py-3">
						<div class="min-w-0 flex-1">
							<p class="truncate text-sm font-medium">
								{video.filename ?? 'Untitled'}
							</p>
							<p class="text-xs text-muted-foreground">
								<span class={statusStyles[video.status]}>{video.status}</span>
								· {formatDate(video.created_at)}
							</p>
						</div>
						{#if video.status === 'ready' || video.status === 'processing'}
							<a
								href={resolve('/watch/[shareId]', { shareId: video.share_id })}
								class="shrink-0 text-sm font-medium text-primary underline-offset-4 hover:underline"
							>
								Watch
							</a>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</CardContent>
</Card>
