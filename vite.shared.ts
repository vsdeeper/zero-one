import { fileURLToPath, URL } from 'node:url';

/**
 * 前端路径别名唯一来源，vite 与 vitest 共用。
 * tsconfig.app.json 的 paths 需与此保持一致（tsconfig 不能 import TS 文件）。
 * `@tests` 仅供测试文件引用公共辅助，业务代码禁止使用（scripts/test-isolation.test.mjs 校验）。
 */
export const alias = {
  '@tests': fileURLToPath(new URL('./tests', import.meta.url)),
  '@': fileURLToPath(new URL('./src', import.meta.url)),
};
