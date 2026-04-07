import '@testing-library/jest-dom';
import { vi } from 'vitest';

vi.mock('$env/static/public', () => ({
	PUBLIC_API_URL: 'http://localhost:8080'
}));
