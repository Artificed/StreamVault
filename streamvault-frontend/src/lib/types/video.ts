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

export interface VideoResponse {
	video_id: string;
	share_id: string;
	status: 'uploading' | 'processing' | 'ready' | 'failed' | 'cancelled';
	filename: string | null;
	streaming_url: string | null;
}

export interface VideoListItem {
	video_id: string;
	share_id: string;
	status: 'processing' | 'ready' | 'failed' | 'cancelled';
	filename: string | null;
	created_at: string;
}
