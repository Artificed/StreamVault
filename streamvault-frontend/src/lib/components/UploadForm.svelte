<script lang="ts">
	import { toast } from 'svelte-sonner';
	import { uploadFile } from '$lib/services/api';
	import { Button } from '$lib/components/ui/button';
	import { Card, CardContent, CardHeader, CardTitle } from '$lib/components/ui/card';
	import { Progress } from '$lib/components/ui/progress';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';

	let { onComplete = () => {} }: { onComplete?: () => void } = $props();

	const MAX_SIZE = 1 * 1024 * 1024 * 1024; // 1 GB
	const ALLOWED_TYPES = [
		'video/mp4',
		'video/webm',
		'video/quicktime',
		'video/x-msvideo',
		'video/x-matroska'
	];

	type Phase = 'idle' | 'uploading' | 'done' | 'error';

	let phase: Phase = $state('idle' as Phase);
	let selectedFile: File | null = $state(null);
	let uploadProgress: number = $state(0);
	let shareId: string = $state('');
	let errorMessage: string = $state('');
	let abortController: AbortController | null = $state(null);
	let copied: boolean = $state(false);

	let shareLink = $derived(
		phase === 'done' && typeof window !== 'undefined'
			? `${window.location.origin}/watch/${shareId}`
			: ''
	);

	function handleFileChange(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		const file = input.files?.[0] ?? null;
		selectedFile = null;

		if (!file) return;

		if (file.size > MAX_SIZE) {
			toast.error('File too large. Maximum size is 1 GB.');
			input.value = '';
			return;
		}

		if (!ALLOWED_TYPES.includes(file.type)) {
			toast.error(`Unsupported file type: ${file.type || 'unknown'}. Please upload a video file.`);
			input.value = '';
			return;
		}

		selectedFile = file;
	}

	async function handleUpload() {
		if (!selectedFile) return;

		const controller = new AbortController();
		abortController = controller;
		phase = 'uploading';
		uploadProgress = 0;

		try {
			const resultShareId = await uploadFile(
				selectedFile,
				(uploadedBytes) => {
					if (selectedFile) {
						uploadProgress = Math.round((uploadedBytes / selectedFile.size) * 100);
					}
				},
				controller.signal
			);
			shareId = resultShareId;
			phase = 'done';
			onComplete();
		} catch (err) {
			if (controller.signal.aborted) {
				phase = 'idle';
				toast.info('Upload cancelled.');
				onComplete();
			} else {
				errorMessage = err instanceof Error ? err.message : 'Upload failed.';
				phase = 'error';
				toast.error(errorMessage);
			}
		} finally {
			abortController = null;
		}
	}

	function handleCancel() {
		abortController?.abort();
	}

	function handleReset() {
		phase = 'idle';
		selectedFile = null;
		uploadProgress = 0;
		shareId = '';
		errorMessage = '';
		copied = false;
	}

	async function handleCopy() {
		if (!shareLink) return;
		try {
			await navigator.clipboard.writeText(shareLink);
			copied = true;
			setTimeout(() => {
				copied = false;
			}, 2000);
		} catch {
			toast.error('Could not copy to clipboard.');
		}
	}
</script>

<Card class="w-full">
	<CardHeader class="mb-4">
		<CardTitle>Upload Video</CardTitle>
	</CardHeader>
	<CardContent>
		{#if phase === 'idle' || phase === 'error'}
			<div class="space-y-4">
				{#if phase === 'error'}
					<p class="text-sm text-destructive">{errorMessage}</p>
				{/if}

				<div class="space-y-2">
					<Label for="file-input">Select a video file (max 1 GB)</Label>
					<Input
						id="file-input"
						type="file"
						accept={ALLOWED_TYPES.join(',')}
						onchange={handleFileChange}
						class="cursor-pointer"
					/>
				</div>

				{#if selectedFile}
					<p class="text-sm text-muted-foreground">
						{selectedFile.name} — {(selectedFile.size / 1024 / 1024).toFixed(1)} MB
					</p>
				{/if}

				<Button onclick={handleUpload} disabled={!selectedFile} class="w-full">Upload</Button>
			</div>
		{:else if phase === 'uploading'}
			<div class="space-y-4">
				<p class="text-sm text-muted-foreground">Uploading… {uploadProgress}%</p>
				<Progress value={uploadProgress} class="h-2" />
				<Button variant="outline" onclick={handleCancel} class="w-full">Cancel</Button>
			</div>
		{:else if phase === 'done'}
			<div class="space-y-4">
				<p class="text-sm font-medium text-green-600">Upload complete!</p>

				<div class="space-y-2">
					<Label for="share-link">Share this link</Label>
					<div class="flex gap-2">
						<Input id="share-link" type="text" readonly value={shareLink} class="flex-1" />
						<Button variant="outline" onclick={handleCopy}>
							{copied ? 'Copied!' : 'Copy'}
						</Button>
					</div>
				</div>

				<Button variant="outline" onclick={handleReset} class="w-full">Upload another</Button>
			</div>
		{/if}
	</CardContent>
</Card>
