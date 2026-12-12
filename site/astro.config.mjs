// The sluice landing page, a 404, and the send and receive screens. No docs framework (the docs
// stay in the repository) and no server. The pages read without script; scripts add the theme
// button, the install tabs and the hero's scene. The send and receive screens are Svelte islands
// (ADR 0009), the only client framework, loaded on those two pages alone. Built to dist/ and served by a Cloudflare Worker with no code of
// its own (wrangler.jsonc, ADR 0022).
import svelte from "@astrojs/svelte";
import { defineConfig } from "astro/config";
import { fonts } from "./fonts.mjs";
import { SITE_URL } from "./src/site";

export default defineConfig({
    site: SITE_URL,
    output: "static",
    trailingSlash: "ignore",
    build: {
        format: "directory",
        // The whole stylesheet is a few KB, so inlining it saves a request before first paint.
        inlineStylesheets: "always",
    },
    fonts,
    integrations: [svelte()],
    // Whitespace that holds a line break is kept as a space, so a sentence that wraps in the source
    // before a link keeps the space before it.
    compressHTML: false,
    vite: {
        // Astro inlines a script under this size. The CSP allows scripts from this origin only, so
        // every script is a file, never inline. The one inline block is the speculation rules in
        // Base.astro, which hold no code and which the CSP admits with 'inline-speculation-rules'.
        build: {
            assetsInlineLimit: 0,
            // The hero's three.js chunk is large on purpose and loads only when the scene can run.
            chunkSizeWarningLimit: 600,
        },
    },
});
