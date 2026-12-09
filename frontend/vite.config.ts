import { fileURLToPath, URL } from "node:url";
import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

export default defineConfig({
    plugins: [vue()],
    resolve: {
        alias: {
            "@": fileURLToPath(new URL("./src", import.meta.url)),
        },
    },
    css: {
        preprocessorOptions: {
            scss: {
                // Every SCSS block (SFC styles and global sheets) gets the
                // shared variables/mixins; write `variables.$m` etc. directly.
                additionalData: `@use "@/app/scss/variables" as variables;\n@use "@/app/scss/mixins" as mixins;\n`,
            },
        },
    },
    server: {
        proxy: {
            "/api": {
                target: "http://localhost:8080",
                changeOrigin: true,
            },
        },
    },
});
