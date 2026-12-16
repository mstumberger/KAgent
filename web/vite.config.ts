import react from '@vitejs/plugin-react'
import { defineConfig, type ProxyOptions } from 'vite'

const ownOrigin: ProxyOptions['configure'] = (proxy) => {
  proxy.on('proxyReqWs', (proxyReq) => proxyReq.setHeader('origin', 'http://127.0.0.1:7878'))
}

// https://vite.dev/config/
export default defineConfig(({ mode }) => ({
  plugins: [react()],
  // The render counter of the speed tests (src/perfCount.ts): on only in `--mode perf`.
  define: { __RENDER_COUNT__: JSON.stringify(mode === 'perf') },
  // `pnpm dev` runs against the daemon that is up (ui-settings.md section 7). The
  // daemon checks the Host header: `changeOrigin` sends it as 127.0.0.1:7878.
  server: {
    proxy: {
      '/api': { target: 'http://127.0.0.1:7878', changeOrigin: true },
      // The sockets take no Origin but the daemon's own (token-guard.md section 4.2): the proxy sends it for the page of 5173.
      '/ws': { target: 'http://127.0.0.1:7878', ws: true, changeOrigin: true, configure: ownOrigin },
      '/live': { target: 'http://127.0.0.1:7878', ws: true, changeOrigin: true, configure: ownOrigin },
    },
  },
}))
