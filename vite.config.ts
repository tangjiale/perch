import { configDefaults, defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
import { resolve } from 'node:path';
export default defineConfig({
  plugins: [react()],
  server: { port: 1420, strictPort: true },
  optimizeDeps: {
    include: [
      'echarts/core',
      'echarts/charts',
      'echarts/components',
      'echarts/renderers',
    ],
  },
  clearScreen: false,
  build: { rollupOptions: { input: { main: resolve(__dirname, 'index.html'), embedded: resolve(__dirname, 'embedded-window.html') } } },
  test: { exclude: [...configDefaults.exclude, 'src-tauri/target/**'] },
});
