import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  build: {
    // Evergreen browsers only: no transpiling down, no modulepreload polyfill.
    target: "es2022",
    modulePreload: { polyfill: false },
  },
});
