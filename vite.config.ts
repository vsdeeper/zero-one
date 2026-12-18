import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { alias } from './vite.shared.ts';

// Tauri 移动端开发时通过 TAURI_DEV_HOST 传入主机地址
const host = process.env.TAURI_DEV_HOST;

// https://vitejs.dev/config/
export default defineConfig({
  plugins: [react()],
  resolve: {
    alias,
  },
  // 避免 Vite 覆盖 Rust 的报错信息
  clearScreen: false,
  server: {
    // Tauri 要求固定端口，端口占用时直接失败
    port: 1420,
    strictPort: true,
    // 固定 IPv4：WebView2 经 localhost 可能走 IPv4，仅监听 IPv6 会导致白屏
    host: host || '127.0.0.1',
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  build: {
    target: process.env.TAURI_ENV_PLATFORM === 'windows' ? 'chrome105' : 'safari13',
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});
