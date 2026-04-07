<script lang="ts">
	import VideoPlayer from '$lib/components/VideoPlayer.svelte';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';

	let shareId = $derived(page.params.shareId!);
</script>

<svelte:head>
	<title>StreamVault — Watch</title>
</svelte:head>

<main class="flex min-h-screen flex-col items-center justify-center bg-slate-50 p-4">
	<div class="w-full max-w-3xl space-y-3">
		<a href={resolve('/')} class="text-sm text-muted-foreground hover:text-foreground">← Back</a>
		<VideoPlayer {shareId} />
	</div>
</main>
