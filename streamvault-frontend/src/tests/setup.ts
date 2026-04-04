import '@testing-library/jest-dom';

// Mock $env/static/public so API service imports don't break in tests
vi.mock('$env/static/public', () => ({
	PUBLIC_API_URL: 'http://localhost:8080'
}));
