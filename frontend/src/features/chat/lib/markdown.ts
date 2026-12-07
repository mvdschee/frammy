import { marked } from "marked";
import DOMPurify from "dompurify";

marked.setOptions({ gfm: true, async: false });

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
