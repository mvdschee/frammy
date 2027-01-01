import { marked } from "marked";
import type { RendererObject, Tokens } from "marked";
import DOMPurify from "dompurify";
import hljs from "highlight.js/lib/core";
import bash from "highlight.js/lib/languages/bash";
import shell from "highlight.js/lib/languages/shell";
import c from "highlight.js/lib/languages/c";
import cpp from "highlight.js/lib/languages/cpp";
import csharp from "highlight.js/lib/languages/csharp";
import css from "highlight.js/lib/languages/css";
import diff from "highlight.js/lib/languages/diff";
import dockerfile from "highlight.js/lib/languages/dockerfile";
import go from "highlight.js/lib/languages/go";
import java from "highlight.js/lib/languages/java";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import kotlin from "highlight.js/lib/languages/kotlin";
import markdown from "highlight.js/lib/languages/markdown";
import php from "highlight.js/lib/languages/php";
import python from "highlight.js/lib/languages/python";
import ruby from "highlight.js/lib/languages/ruby";
import rust from "highlight.js/lib/languages/rust";
import scss from "highlight.js/lib/languages/scss";
import sql from "highlight.js/lib/languages/sql";
import swift from "highlight.js/lib/languages/swift";
import ini from "highlight.js/lib/languages/ini";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";

const languages: Record<string, Parameters<typeof hljs.registerLanguage>[1]> = {
    bash,
    shell,
    c,
    cpp,
    csharp,
    css,
    diff,
    dockerfile,
    go,
    java,
    javascript,
    json,
    kotlin,
    markdown,
    php,
    python,
    ruby,
    rust,
    scss,
    sql,
    swift,
    typescript,
    xml,
    yaml,
};

for (const [name, grammar] of Object.entries(languages)) {
    hljs.registerLanguage(name, grammar);
}

hljs.registerLanguage("toml", ini);

function escapeHtml(code: string): string {
    return code.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

const copyIcon =
    `<svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none"` +
    ` stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">` +
    `<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/>` +
    `<path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>` +
    `</svg>`;

function codeBlockHtml(code: string, lang: string): string {
    const highlighted =
        lang !== "" && hljs.getLanguage(lang) !== undefined
            ? hljs.highlight(code, { language: lang }).value
            : escapeHtml(code);
    return (
        `<div class="code-block">` +
        `<div class="code-block-top">` +
        `<span class="code-block-lang">${escapeHtml(lang)}</span>` +
        `<button class="code-block-copy" type="button" aria-label="Copy code">${copyIcon}</button>` +
        `</div>` +
        `<pre><code class="hljs">${highlighted}</code></pre>` +
        `</div>`
    );
}

const renderer: RendererObject = {
    code(token: Tokens.Code): string {
        return codeBlockHtml(token.text, token.lang?.match(/^\S*/)?.[0] ?? "");
    },
    // Tables scroll sideways instead of squeezing their columns: the wrapper
    // is the scroll box, the table keeps a readable minimum width.
    table(token: Tokens.Table): string {
        const header = token.header.map((cell) => this.tablecell(cell)).join("");
        const rows = token.rows.map((row) => row.map((cell) => this.tablecell(cell)).join(""));
        const head = this.tablerow({ text: header });
        const body = rows.length > 0 ? `<tbody>${rows.map((text) => this.tablerow({ text })).join("")}</tbody>` : "";
        return `<div class="table-scroll"><table><thead>${head}</thead>${body}</table></div>`;
    },
};

marked.use({ gfm: true, async: false, renderer });

DOMPurify.addHook("afterSanitizeAttributes", (node) => {
    if (node instanceof HTMLAnchorElement) {
        node.setAttribute("target", "_blank");
        node.setAttribute("rel", "noopener noreferrer");
    }
});

export function renderMarkdown(source: string | null | undefined): string {
    if (!source) return "";
    return DOMPurify.sanitize(marked.parse(source) as string, { ADD_ATTR: ["target", "rel"] });
}

export function renderCodeBlock(code: string, lang: string): string {
    return DOMPurify.sanitize(codeBlockHtml(code, lang), { ADD_ATTR: ["target", "rel"] });
}
