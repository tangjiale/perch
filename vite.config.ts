import { configDefaults, defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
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
  build: {
    rollupOptions: {
      input: {
        main: 'index.html',
        embedded: 'embedded-window.html',
        recordingHud: 'recording-hud.html',
      },
    },
  },
  test: { exclude: [...configDefaults.exclude, 'src-tauri/target/**'] },
});
