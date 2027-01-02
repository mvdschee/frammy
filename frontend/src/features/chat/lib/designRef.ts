// The element reference a select-mode pick attaches to a user message. It is
// plain text at the top of the message (`[design-ref] <json>`) so the model
// gets the exact artifact file, CSS selector and text snippet with almost no
// tokens; the message bubble renders the same line as a chip.
export interface DesignReference {
    file: string;
    selector: string;
    text: string;
}

export const DESIGN_REF_MARKER = "[design-ref]";

// The outline drawn for the hovered element, in the coordinate space of the
// element it is positioned in.
export interface PickRect {
    x: number;
    y: number;
    w: number;
    h: number;
}

const FILE_MAX = 200;
const SELECTOR_MAX = 300;
const TEXT_MAX = 160;
// Frames report coordinates from untrusted page content; an absurd value only
// misplaces the outline, so it is clamped instead of rejected.
const PICK_COORD_MAX = 20000;

function cleanString(value: unknown, max: number): string | null {
    if (typeof value !== "string") return null;
    const trimmed = value.trim();
    if (!trimmed) return null;
    return trimmed.slice(0, max);
}

// Validates and clamps a reference from a frame message or a parsed line; null
// when the file or selector is missing.
export function cleanDesignRef(value: unknown): DesignReference | null {
    if (!value || typeof value !== "object") return null;
    const raw = value as Record<string, unknown>;
    const file = cleanString(raw.file, FILE_MAX);
    const selector = cleanString(raw.selector, SELECTOR_MAX);
    if (!file || !selector) return null;
    const text = cleanString(raw.text, TEXT_MAX) ?? "";
    return { file, selector, text };
}

function clampPickCoord(value: unknown): number | null {
    if (typeof value !== "number" || !Number.isFinite(value)) return null;
    return Math.min(PICK_COORD_MAX, Math.max(0, value));
}

// Validates and clamps a hover rect from a frame message; null when a
// coordinate is missing or the rect has no area.
export function cleanPickRect(raw: unknown): PickRect | null {
    if (!raw || typeof raw !== "object") return null;
    const value = raw as Record<string, unknown>;
    const x = clampPickCoord(value.x);
    const y = clampPickCoord(value.y);
    const w = clampPickCoord(value.w);
    const h = clampPickCoord(value.h);
    if (x === null || y === null || w === null || h === null || w <= 0 || h <= 0) return null;
    return { x, y, w, h };
}

// Maps a rect in a frame's own client pixels onto the box of the element that
// contains the frame, scaling by the frame's rendered size so the outline
// matches the render.
export function mapFrameRect(frame: HTMLIFrameElement, container: Element | null, rect: PickRect): PickRect {
    const frameRect = frame.getBoundingClientRect();
    const containerRect = container?.getBoundingClientRect();
    const scaleX = frame.clientWidth > 0 ? frameRect.width / frame.clientWidth : 1;
    const scaleY = frame.clientHeight > 0 ? frameRect.height / frame.clientHeight : 1;
    return {
        x: frameRect.left - (containerRect?.left ?? 0) + rect.x * scaleX,
        y: frameRect.top - (containerRect?.top ?? 0) + rect.y * scaleY,
        w: rect.w * scaleX,
        h: rect.h * scaleY,
    };
}

export function pickRectStyle(rect: PickRect | null): Record<string, string> | undefined {
    if (!rect) return undefined;
    return {
        left: `${rect.x}px`,
        top: `${rect.y}px`,
        width: `${rect.w}px`,
        height: `${rect.h}px`,
    };
}

// A short label for the picked page: its file name without the extension
// (`/artifact/menu.html` shows as `menu`).
export function designRefFileLabel(file: string): string {
    const parts = file.split("/").filter(Boolean);
    const tail = parts[parts.length - 1] ?? file;
    const dot = tail.lastIndexOf(".");
    return dot > 0 ? tail.slice(0, dot) : tail;
}

// The wire format sent to the model and saved with the message.
export function composeDesignRef(ref: DesignReference, content: string): string {
    const clean = cleanDesignRef(ref);
    if (!clean) return content;
    const line = `${DESIGN_REF_MARKER} ${JSON.stringify(clean)}`;
    return content ? `${line}\n\n${content}` : line;
}

// Splits a leading reference line off a user message. Anything that is not a
// complete, valid marker line renders as plain text.
export function splitDesignRef(content: string): { ref: DesignReference | null; content: string } {
    if (!content.startsWith(DESIGN_REF_MARKER)) return { ref: null, content };
    const newline = content.indexOf("\n");
    const first = newline === -1 ? content : content.slice(0, newline);
    const rest = newline === -1 ? "" : content.slice(newline + 1).replace(/\n/, "");
    const payload = first.slice(DESIGN_REF_MARKER.length).trim();
    if (!payload) return { ref: null, content };
    let parsed: unknown;
    try {
        parsed = JSON.parse(payload);
    } catch {
        return { ref: null, content };
    }
    const ref = cleanDesignRef(parsed);
    if (!ref) return { ref: null, content };
    return { ref, content: rest };
}
