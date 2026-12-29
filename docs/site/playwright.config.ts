import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './smoke',
  testIgnore: '**/*.unit.test.ts',
  webServer: {
    command: 'npm run preview',
    url: 'http://localhost:4173/',
    reuseExistingServer: !process.env.CI,
    timeout: 120_000,
  },
  use: { baseURL: 'http://localhost:4173' },
});
