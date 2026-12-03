import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The built dist is embedded into the drover binary by crates/drover-web
// (rust-embed embeds on `cargo build --release`; dev builds read this
// folder live). dist/.keep is re-created by `npm run build` — it is the
// fresh-clone placeholder that lets cargo compile before the first build.
export default defineConfig({
  plugins: [react()],
  build: { outDir: "dist", emptyOutDir: true },
});
