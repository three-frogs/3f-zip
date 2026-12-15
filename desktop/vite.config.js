import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

// Tauri 桌面端前端构建配置
export default defineConfig({
  plugins: [vue()],
  clearScreen: false,
  server: {
    port: 1520,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] }
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    // WebView2（Chromium 内核）支持较新语法，无需过度降级
    target: 'chrome110',
    chunkSizeWarningLimit: 1200
  }
})