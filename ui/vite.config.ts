import { defineConfig } from "vitest/config";
import tailwindcss from "@tailwindcss/vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  server: { port: 1420, strictPort: true },
  worker: { format: "es" },
  resolve: { conditions: ["browser"] },
  test: { environment: "jsdom", setupFiles: "./src/test-worker.ts" },
});
