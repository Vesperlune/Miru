import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";
import tailwindcss from "@tailwindcss/vite";

/** Inlines emitted JS/CSS bundles directly into dist/index.html to eliminate cold-start protocol round-trips. */
function inlineSingleHtmlPlugin(): Plugin {
  return {
    name: "miru-inline-single-html",
    enforce: "post",
    apply: "build",
    generateBundle(_options, bundle) {
      const htmlAsset = bundle["index.html"];
      if (!htmlAsset || htmlAsset.type !== "asset" || typeof htmlAsset.source !== "string") {
        return;
      }

      let html = htmlAsset.source;
      const toDelete: string[] = [];

      for (const [fileName, output] of Object.entries(bundle)) {
        if (output.type === "asset" && fileName.endsWith(".css")) {
          const cssText = typeof output.source === "string"
            ? output.source
            : Buffer.from(output.source).toString("utf8");
          const escapedCss = cssText.replace(/<\/style/gi, "<\\/style");
          const hrefRe = new RegExp(
            `<link\\b[^>]*href=["']\\/?${fileName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}["'][^>]*>`,
            "gi",
          );
          const nextHtml = html.replace(hrefRe, () => `<style>${escapedCss}</style>`);
          if (nextHtml !== html) {
            html = nextHtml;
            toDelete.push(fileName);
          }
        } else if (output.type === "chunk" && fileName.endsWith(".js")) {
          const escapedJs = output.code.replace(/<\/script/gi, "<\\/script");
          const srcRe = new RegExp(
            `<script\\b[^>]*src=["']\\/?${fileName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}["'][^>]*><\\/script>`,
            "gi",
          );
          const nextHtml = html.replace(srcRe, () => `<script type="module">${escapedJs}</script>`);
          if (nextHtml !== html) {
            html = nextHtml;
            toDelete.push(fileName);
          }
        }
      }

      html = html.replace(/<link\b[^>]*rel=["']modulepreload["'][^>]*>\s*/gi, "");

      for (const fileName of toDelete) {
        delete bundle[fileName];
      }

      htmlAsset.source = html;
    },
  };
}

export default defineConfig({
  plugins: [solid(), tailwindcss(), inlineSingleHtmlPlugin()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  build: {
    target: "esnext",
    assetsInlineLimit: 40960,
    cssCodeSplit: false,
  },
});
