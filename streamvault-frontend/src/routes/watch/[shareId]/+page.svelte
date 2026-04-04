<script lang="ts">
	import VideoPlayer from '$lib/components/VideoPlayer.svelte';
	import { page } from '$app/stores';

	const shareId = $page.params.shareId!;
</script>

<svelte:head>
	<title>StreamVault — Watch</title>
</svelte:head>

<main class="flex min-h-screen flex-col items-center justify-center bg-slate-50 p-4">
	<div class="w-full max-w-3xl">
		<VideoPlayer {shareId} />
	</div>
</main>
