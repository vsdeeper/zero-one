import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
import { fileURLToPath, URL } from 'node:url';
import { alias } from './vite.shared.ts';

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias,
  },
  test: {
    coverage: {
      provider: 'v8',
      include: ['src/**/*.{ts,tsx}'],
      exclude: [
        '**/*.test.*',
        '**/types.ts',
        '**/index.ts',
        '**/*.d.ts',
        'src/lib/api/bindings/**',
        'src/constants/generated/**',
        // 应用入口只做挂载，无逻辑可测
        'src/main.tsx',
      ],
      reporter: ['text', 'html', 'json-summary'],
      // 目录门槛按目录聚合判定，避免整块模块无测试被全局均值掩盖；不用 perFile，纯类型/转导出文件无语句会被误判
      thresholds: {
        statements: 80,
        functions: 80,
        branches: 70,
        lines: 80,
        'src/components/**': { statements: 80, functions: 80, branches: 75, lines: 80 },
        'src/features/**': { statements: 80, functions: 80, branches: 70, lines: 80 },
        'src/lib/**': { statements: 90, functions: 90, branches: 85, lines: 90 },
        'src/utils/**': { statements: 95, functions: 95, branches: 90, lines: 95 },
      },
    },
    projects: [
      {
        extends: true,
        test: {
          name: 'node',
          environment: 'node',
          include: ['src/**/*.test.ts', 'scripts/**/*.test.mjs'],
        },
      },
      {
        extends: true,
        test: {
          name: 'dom',
          environment: 'jsdom',
          include: ['src/**/*.test.tsx'],
          setupFiles: [fileURLToPath(new URL('./tests/setup-dom.ts', import.meta.url))],
        },
      },
    ],
  },
});
