import { defineConfig } from "vite";

// The Rust service mounts this independently-built application at /web/.
export default defineConfig({ base: "/web/" });
