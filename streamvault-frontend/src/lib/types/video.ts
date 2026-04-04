export interface InitiateUploadResponse {
	video_id: string;
	share_id: string;
	upload_id: string;
	presigned_urls: string[];
}

export interface PartEtag {
	part_number: number;
	etag: string;
}

export interface CompleteUploadResponse {
	video_id: string;
	share_id: string;
	status: string;
}

export type UploadState =
	| { phase: 'idle' }
	| { phase: 'uploading'; progress: number }
	| { phase: 'done'; shareId: string }
	| { phase: 'error'; message: string };
