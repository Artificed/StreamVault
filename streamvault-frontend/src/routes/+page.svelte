<script lang="ts">
	import UploadForm from '$lib/components/UploadForm.svelte';
	import VideoList from '$lib/components/VideoList.svelte';

	let refreshKey = $state(0);
</script>

<svelte:head>
	<title>StreamVault</title>
</svelte:head>

<main class="min-h-screen bg-slate-50 p-8">
	<div class="mx-auto max-w-2xl space-y-6">
		<UploadForm onComplete={() => refreshKey++} />
		<VideoList {refreshKey} />
	</div>
</main>
