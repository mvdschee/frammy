<template>
    <div class="design-canvas">
        <header class="canvas-bar">
            <button
                class="canvas-bar-toggle"
                type="button"
                :aria-expanded="navOpen"
                aria-controls="canvas-nav"
                @click="navOpen = !navOpen"
            >
                <span class="canvas-bar-count">{{ canvas.artboards.length }}</span>
                <span class="canvas-bar-current">{{ currentTitle }}</span>
                <svg class="canvas-bar-chevron" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M6 9l6 6 6-6" />
                </svg>
            </button>
        </header>
        <div v-if="navOpen" class="canvas-scrim" @click="navOpen = false"></div>
        <nav
            id="canvas-nav"
            class="canvas-nav"
            :aria-label="t('artifacts.canvasArtboards')"
            :data-open="navOpen ? 'true' : undefined"
        >
            <span class="canvas-nav-group">{{ t("artifacts.canvasArtboards") }}</span>
            <button
                v-for="(artboard, index) in canvas.artboards"
                :key="`page:${artboard.file}:${index}`"
                class="canvas-nav-item"
                :class="{ active: active === index }"
                type="button"
                :aria-current="active === index ? 'true' : undefined"
                @click="focusArtboard(index)"
            >
                {{ artboard.title }}
            </button>
        </nav>
        <div
            ref="viewportEl"
            class="canvas-viewport"
            :class="{ 'pan-mode': panMode }"
            @wheel.prevent="onWheel"
            @pointerdown="onPointerDown"
            @pointermove="onPointerMove"
            @pointerup="onPointerUp"
            @pointercancel="onPointerUp"
            @pointerleave="clearHover"
        >
            <div class="canvas-stage" :style="stageStyle">
                <div
                    v-for="(artboard, index) in canvas.artboards"
                    :key="`${artboard.file}:${index}`"
                    class="artboard"
                    :class="{ active: active === index }"
                    :style="artboardStyle(artboard)"
                >
                    <span class="artboard-title" :style="titleStyle">{{ artboard.title }}</span>
                    <iframe
                        :ref="(el) => setFrame(index, artboard.file, el)"
                        class="artboard-frame"
                        :src="fileUrl(artboard.file)"
                        :title="artboard.title"
                        sandbox="allow-scripts allow-forms allow-popups"
                        @load="onFrameLoad"
                    ></iframe>
                </div>
                <p
                    v-for="(note, index) in canvas.annotations"
                    :key="`note:${index}`"
                    class="canvas-note"
                    :class="noteKindClass(note)"
                    :style="noteStyle(note)"
                >
                    {{ note.text }}
                </p>
            </div>
            <div v-if="hoverRect" class="pick-hover" :style="hoverStyle" aria-hidden="true"></div>
            <div v-if="panMode" class="pan-overlay" aria-hidden="true"></div>
            <div class="canvas-controls" @pointerdown.stop @wheel.stop>
                <button
                    class="canvas-action"
                    :class="{ active: !panMode }"
                    type="button"
                    :aria-pressed="!panMode"
                    :aria-label="t('artifacts.canvasSelect')"
                    :title="t('artifacts.canvasSelect')"
                    @click="panMode = false"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M5 3l14 7-6 2-2 6z" />
                    </svg>
                </button>
                <button
                    class="canvas-action"
                    :class="{ active: panMode }"
                    type="button"
                    :aria-pressed="panMode"
                    :aria-label="t('artifacts.canvasPan')"
                    :title="t('artifacts.canvasPan')"
                    @click="panMode = !panMode"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M18 11V6a2 2 0 0 0-4 0v5" />
                        <path d="M14 10V4a2 2 0 0 0-4 0v6" />
                        <path d="M10 10.5V6a2 2 0 0 0-4 0v8" />
                        <path
                            d="M18 8a2 2 0 0 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15"
                        />
                    </svg>
                </button>
                <button
                    class="canvas-action"
                    type="button"
                    :aria-label="t('artifacts.canvasZoomOut')"
                    :title="t('artifacts.canvasZoomOut')"
                    @click="zoomBy(1 / ZOOM_STEP)"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <circle cx="11" cy="11" r="7" />
                        <path d="M8 11h6M20 20l-3.5-3.5" />
                    </svg>
                </button>
                <span class="zoom-readout" aria-hidden="true">{{ zoomLabel }}</span>
                <button
                    class="canvas-action"
                    type="button"
                    :aria-label="t('artifacts.canvasZoomIn')"
                    :title="t('artifacts.canvasZoomIn')"
                    @click="zoomBy(ZOOM_STEP)"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <circle cx="11" cy="11" r="7" />
                        <path d="M8 11h6M11 8v6M20 20l-3.5-3.5" />
                    </svg>
                </button>
                <button
                    class="canvas-action"
                    type="button"
                    :aria-label="t('artifacts.canvasFit')"
                    :title="t('artifacts.canvasFit')"
                    @click="fitAll"
                >
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path
                            d="M3 7V5a2 2 0 0 1 2-2h2M17 3h2a2 2 0 0 1 2 2v2M21 17v2a2 2 0 0 1-2 2h-2M7 21H5a2 2 0 0 1-2-2v-2"
                        />
                    </svg>
                </button>
            </div>
        </div>
    </div>
</template>

<script lang="ts" setup>
import { computed, onBeforeUnmount, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import type { CanvasAnnotation, CanvasArtboard, CanvasDocument } from "@/features/artifacts/api/artifacts";
import {
    cleanDesignRef,
    cleanPickRect,
    mapFrameRect,
    pickRectStyle,
    type DesignReference,
    type PickRect,
} from "../lib/designRef";
import { t } from "@/i18n";

// The design canvas: lays out the artboards from canvas.json at their canvas
// positions and sizes on a pannable, zoomable stage. The pages open from a
// compact popout menu over the stage on every screen size, so the page list
// never takes width away from the canvas. Every artboard is a live page in
// its own opaque-origin sandboxed iframe (same sandbox and preview token as
// the single-page preview), so the canvas composes frames directly in the app
// origin instead of nesting them inside a preview document. Each page opts
// into the preview route's wheel bridge (`?canvas=1`), which forwards
// trackpad zoom over an artboard to this canvas instead of letting the app
// zoom. The same bridge carries element picking: the select tool (the normal
// tool while the pan hand is off) tells each frame it is active, and hover and
// pick messages from the frame draw the outline and emit a design reference.
const props = defineProps<{
    artifactId: string;
    baseUrl: string;
    bust: number;
    canvas: CanvasDocument;
}>();
const emit = defineEmits<{ loaded: []; pick: [reference: DesignReference] }>();

const MIN_SCALE = 0.05;
const MAX_SCALE = 4;
// Fits never upscale past 100%; zoom controls may go further.
const MAX_FIT_SCALE = 1;
const ZOOM_STEP = 1.25;
// Screen-pixel margin kept around fitted content.
const FIT_PADDING = 28;
// Estimated height of a text annotation, used for fit bounds only.
const NOTE_HEIGHT = 48;
// Stored per artifact so leaving the page or reloading returns the user to the
// same zoomed/panned spot.
const VIEW_STORAGE_PREFIX = "frammy.canvas.view.";
const VIEW_SAVE_DEBOUNCE_MS = 150;
// Trackpad wheel and pinch deltas arrive every frame and are much smaller
// than a mouse wheel notch; these keep both responsive. Pinch (ctrl+wheel)
// gets a higher sensitivity because its per-event delta is the smallest.
const WHEEL_SENSITIVITY = 0.0035;
const PINCH_SENSITIVITY = 0.012;

interface Rect {
    x: number;
    y: number;
    w: number;
    h: number;
}

// Center in canvas coordinates + zoom, independent of the viewport size, so a
// restored view keeps the same content centered even when the panel resized.
interface SavedView {
    layout: string;
    k: number;
    cx: number;
    cy: number;
    active: number | null;
}

interface CanvasWheelMessage {
    type: "frammy:canvas-wheel";
    deltaY: number;
    deltaMode: number;
    ctrlKey: boolean;
    clientX: number;
    clientY: number;
}

interface CanvasGestureMessage {
    type: "frammy:canvas-gesture";
    factor: number;
    clientX: number;
    clientY: number;
}

type FrameMessage = Partial<Omit<CanvasWheelMessage & CanvasGestureMessage, "type">> & {
    type?: string;
    rect?: unknown;
    selector?: unknown;
    text?: unknown;
};

const viewportEl = ref<HTMLDivElement | null>(null);
const camera = reactive({ x: 0, y: 0, k: 1 });
const panMode = ref(false);
const active = ref<number | null>(null);
const navOpen = ref(false);
const frames = new Map<HTMLIFrameElement, { index: number; file: string }>();
const hoverRect = ref<PickRect | null>(null);
const hoverStyle = computed(() => pickRectStyle(hoverRect.value));

// Re-fit on viewport resize until the user moves the camera (or presses fit).
let followFit = true;
let pan: { pointerId: number; startX: number; startY: number; originX: number; originY: number } | null = null;
let frameLoaded = false;
let observer: ResizeObserver | null = null;
let viewportNode: HTMLDivElement | null = null;
let gestureScale = 1;
let pendingView: SavedView | null = null;
let saveTimer: ReturnType<typeof setTimeout> | null = null;
const viewStorageKey = `${VIEW_STORAGE_PREFIX}${props.artifactId}`;

function clamp(value: number, min: number, max: number): number {
    return Math.min(max, Math.max(min, value));
}

const bounds = computed<Rect>(() => {
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    const include = (x: number, y: number, w: number, h: number): void => {
        minX = Math.min(minX, x);
        minY = Math.min(minY, y);
        maxX = Math.max(maxX, x + w);
        maxY = Math.max(maxY, y + h);
    };
    for (const artboard of props.canvas.artboards) include(artboard.x, artboard.y, artboard.w, artboard.h);
    for (const note of props.canvas.annotations) include(note.x, note.y, note.w ?? note.maxW ?? 0, NOTE_HEIGHT);
    return { x: minX, y: minY, w: maxX - minX, h: maxY - minY };
});

// Reloading the same files re-delivers a new document object; only a real
// layout change resets the camera, so a reload keeps the user's view.
const layoutKey = computed(
    () =>
        props.canvas.artboards.map((a) => `${a.file}:${a.x}:${a.y}:${a.w}:${a.h}`).join("|") +
        "#" +
        props.canvas.annotations.map((n) => `${n.x}:${n.y}:${n.w ?? ""}:${n.text}`).join("|"),
);

const currentTitle = computed(() => {
    const artboard = active.value === null ? null : props.canvas.artboards[active.value];
    return artboard?.title ?? t("artifacts.canvasArtboards");
});

function readSavedView(): SavedView | null {
    let raw: string | null = null;
    try {
        raw = sessionStorage.getItem(viewStorageKey);
    } catch {
        return null;
    }
    if (!raw) return null;
    try {
        const value = JSON.parse(raw) as Partial<SavedView>;
        if (
            value.layout !== layoutKey.value ||
            typeof value.k !== "number" ||
            !Number.isFinite(value.k) ||
            typeof value.cx !== "number" ||
            !Number.isFinite(value.cx) ||
            typeof value.cy !== "number" ||
            !Number.isFinite(value.cy)
        ) {
            return null;
        }
        const savedActive =
            typeof value.active === "number" &&
            Number.isInteger(value.active) &&
            value.active >= 0 &&
            value.active < props.canvas.artboards.length
                ? value.active
                : null;
        return { layout: value.layout, k: value.k, cx: value.cx, cy: value.cy, active: savedActive };
    } catch {
        return null;
    }
}

// Applies the saved camera once the viewport has a real size; a hidden panel
// reports zero width, so the restore waits for the first visible resize.
function applyPendingView(): boolean {
    if (!pendingView) return false;
    const { w, h } = viewportSize();
    if (w <= 0 || h <= 0) return false;
    const view = pendingView;
    pendingView = null;
    if (view.layout !== layoutKey.value) return false;
    active.value = view.active;
    followFit = false;
    camera.k = clamp(view.k, MIN_SCALE, MAX_SCALE);
    camera.x = w / 2 - view.cx * camera.k;
    camera.y = h / 2 - view.cy * camera.k;
    return true;
}

function saveView(): void {
    const { w, h } = viewportSize();
    if (w <= 0 || h <= 0) return;
    const view: SavedView = {
        layout: layoutKey.value,
        k: camera.k,
        cx: (w / 2 - camera.x) / camera.k,
        cy: (h / 2 - camera.y) / camera.k,
        active: active.value,
    };
    try {
        sessionStorage.setItem(viewStorageKey, JSON.stringify(view));
    } catch {
        // Private mode or quota: keeping the camera is best effort.
    }
}

function scheduleViewSave(): void {
    if (saveTimer !== null) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
        saveTimer = null;
        saveView();
    }, VIEW_SAVE_DEBOUNCE_MS);
}

function flushViewSave(): void {
    if (saveTimer !== null) {
        clearTimeout(saveTimer);
        saveTimer = null;
    }
    saveView();
}

function viewportSize(): { w: number; h: number } {
    const el = viewportEl.value;
    return { w: el?.clientWidth ?? 0, h: el?.clientHeight ?? 0 };
}

function applyFit(rect: Rect): void {
    const { w: vw, h: vh } = viewportSize();
    if (vw <= 0 || vh <= 0 || rect.w <= 0 || rect.h <= 0) return;
    camera.k = clamp(
        Math.min((vw - FIT_PADDING * 2) / rect.w, (vh - FIT_PADDING * 2) / rect.h),
        MIN_SCALE,
        MAX_FIT_SCALE,
    );
    camera.x = (vw - rect.w * camera.k) / 2 - rect.x * camera.k;
    camera.y = (vh - rect.h * camera.k) / 2 - rect.y * camera.k;
}

function fitAll(): void {
    active.value = null;
    followFit = true;
    applyFit(bounds.value);
}

function focusArtboard(index: number): void {
    const artboard = props.canvas.artboards[index];
    if (!artboard) return;
    navOpen.value = false;
    if (active.value === index) {
        active.value = null;
        return;
    }
    active.value = index;
    followFit = false;
    applyFit({ x: artboard.x, y: artboard.y, w: artboard.w, h: artboard.h });
}

function zoomAt(screenX: number, screenY: number, factor: number): void {
    const next = clamp(camera.k * factor, MIN_SCALE, MAX_SCALE);
    if (next === camera.k) return;
    // Keep the stage point under the pointer fixed.
    camera.x = screenX - (screenX - camera.x) * (next / camera.k);
    camera.y = screenY - (screenY - camera.y) * (next / camera.k);
    camera.k = next;
    followFit = false;
}

function zoomBy(factor: number): void {
    const { w, h } = viewportSize();
    zoomAt(w / 2, h / 2, factor);
}

const zoomLabel = computed(() => `${Math.round(camera.k * 100)}%`);

function wheelDelta(deltaY: number, deltaMode: number): number {
    if (deltaMode === 1) return deltaY * 16;
    if (deltaMode === 2) return deltaY * viewportSize().h;
    return deltaY;
}

function wheelZoomFactor(deltaY: number, pinch: boolean): number {
    return Math.exp(-deltaY * (pinch ? PINCH_SENSITIVITY : WHEEL_SENSITIVITY));
}

function onWheel(event: WheelEvent): void {
    const el = viewportEl.value;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const delta = wheelDelta(event.deltaY, event.deltaMode);
    zoomAt(event.clientX - rect.left, event.clientY - rect.top, wheelZoomFactor(delta, event.ctrlKey));
}

function setFrame(index: number, file: string, el: unknown): void {
    if (el instanceof HTMLIFrameElement) {
        frames.set(el, { index, file });
        return;
    }
    for (const frame of Array.from(frames.keys())) {
        if (!frame.isConnected) frames.delete(frame);
    }
}

function frameForSource(
    source: MessageEventSource | null,
): { frame: HTMLIFrameElement; index: number; file: string } | null {
    for (const [frame, meta] of frames) {
        if (frame.contentWindow === source) return { frame, ...meta };
    }
    return null;
}

function frameScale(frame: HTMLIFrameElement): number {
    const frameRect = frame.getBoundingClientRect();
    return frame.clientWidth > 0 ? frameRect.width / frame.clientWidth : camera.k;
}

// An artboard's event coordinates are in its own unscaled layout pixels; map
// them back onto the canvas viewport through the frame's transformed rect.
function viewportPoint(frame: HTMLIFrameElement, clientX: number, clientY: number): { x: number; y: number } | null {
    const viewport = viewportEl.value;
    if (!viewport) return null;
    const frameRect = frame.getBoundingClientRect();
    const viewportRect = viewport.getBoundingClientRect();
    const scale = frameScale(frame);
    return {
        x: frameRect.left - viewportRect.left + clientX * scale,
        y: frameRect.top - viewportRect.top + clientY * scale,
    };
}

function clearHover(): void {
    hoverRect.value = null;
}

function postPickMode(frame: HTMLIFrameElement): void {
    frame.contentWindow?.postMessage({ type: "frammy:pick-mode", active: !panMode.value }, "*");
}

function postPickModeAll(): void {
    for (const frame of frames.keys()) postPickMode(frame);
}

// Zoom events relayed from an artboard's sandboxed iframe by the preview
// route's canvas bridge, plus pick mode messages. Only messages whose source
// is one of our artboard frames are accepted.
function onMessage(event: MessageEvent): void {
    const data = event.data as FrameMessage | null;
    if (!data || typeof data !== "object") return;
    const match = frameForSource(event.source);
    if (!match) return;
    if (data.type === "frammy:pick-hover" || data.type === "frammy:pick-select") {
        if (panMode.value) return;
        if (data.type === "frammy:pick-hover") {
            const rect = data.rect === null ? null : cleanPickRect(data.rect);
            hoverRect.value = rect && viewportEl.value ? mapFrameRect(match.frame, viewportEl.value, rect) : null;
            return;
        }
        clearHover();
        const reference = cleanDesignRef({
            file: `/artifact/${match.file.replace(/^\/+/, "")}`,
            selector: data.selector,
            text: data.text,
        });
        if (reference) emit("pick", reference);
        return;
    }
    if (data.type !== "frammy:canvas-wheel" && data.type !== "frammy:canvas-gesture") return;
    const point = viewportPoint(match.frame, data.clientX ?? 0, data.clientY ?? 0);
    if (!point) return;
    if (data.type === "frammy:canvas-gesture") {
        if (typeof data.factor === "number" && Number.isFinite(data.factor)) {
            zoomAt(point.x, point.y, data.factor);
        }
        return;
    }
    const delta = wheelDelta(data.deltaY ?? 0, data.deltaMode ?? 0);
    zoomAt(point.x, point.y, wheelZoomFactor(delta, data.ctrlKey ?? false));
}

// Safari trackpad pinch fires gesture events (not ctrl+wheel); handle them on
// the canvas itself so a pinch over the background zooms the canvas rather
// than the browser page.
function onGestureStart(event: Event): void {
    event.preventDefault();
    gestureScale = 1;
}

function onGestureChange(event: Event): void {
    event.preventDefault();
    const gesture = event as Event & { scale?: number; clientX?: number; clientY?: number };
    if (typeof gesture.scale !== "number" || !Number.isFinite(gesture.scale)) return;
    const factor = gesture.scale / gestureScale;
    gestureScale = gesture.scale;
    const el = viewportEl.value;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const x = typeof gesture.clientX === "number" ? gesture.clientX - rect.left : rect.width / 2;
    const y = typeof gesture.clientY === "number" ? gesture.clientY - rect.top : rect.height / 2;
    zoomAt(x, y, factor);
}

function onGestureEnd(event: Event): void {
    event.preventDefault();
    gestureScale = 1;
}

function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape" && navOpen.value) navOpen.value = false;
}

function onPointerDown(event: PointerEvent): void {
    const onBackground = event.target === viewportEl.value;
    if (!panMode.value && !onBackground) return;
    if (event.button !== 0 && event.button !== 1) return;
    const el = viewportEl.value;
    if (!el) return;
    el.setPointerCapture(event.pointerId);
    pan = {
        pointerId: event.pointerId,
        startX: event.clientX,
        startY: event.clientY,
        originX: camera.x,
        originY: camera.y,
    };
    followFit = false;
    event.preventDefault();
}

function onPointerMove(event: PointerEvent): void {
    clearHover();
    if (!pan || event.pointerId !== pan.pointerId) return;
    camera.x = pan.originX + (event.clientX - pan.startX);
    camera.y = pan.originY + (event.clientY - pan.startY);
}

function onPointerUp(event: PointerEvent): void {
    if (!pan || event.pointerId !== pan.pointerId) return;
    pan = null;
    const el = viewportEl.value;
    if (el?.hasPointerCapture(event.pointerId)) el.releasePointerCapture(event.pointerId);
}

function fileUrl(file: string): string {
    const path = file.split("/").map(encodeURIComponent).join("/");
    return `${props.baseUrl}${path}?t=${props.bust}&canvas=1`;
}

function onFrameLoad(event: Event): void {
    const frame = event.target;
    if (frame instanceof HTMLIFrameElement) postPickMode(frame);
    if (frameLoaded) return;
    frameLoaded = true;
    emit("loaded");
}

const stageStyle = computed(() => ({
    transform: `translate(${camera.x}px, ${camera.y}px) scale(${camera.k})`,
}));

// Artboard labels stay a constant screen size, so they scale back against the
// canvas zoom, but never past their own canvas size: zooming out must not
// grow a label upward into the annotation space above the artboard.
const titleStyle = computed(() => ({ transform: `scale(${Math.min(1, 1 / camera.k)})` }));

function artboardStyle(artboard: CanvasArtboard): Record<string, string> {
    return {
        left: `${artboard.x}px`,
        top: `${artboard.y}px`,
        width: `${artboard.w}px`,
        height: `${artboard.h}px`,
    };
}

function noteStyle(note: CanvasAnnotation): Record<string, string> {
    const style: Record<string, string> = { left: `${note.x}px`, top: `${note.y}px` };
    if (note.w !== undefined) style.width = `${note.w}px`;
    if (note.maxW !== undefined) style.maxWidth = `${note.maxW}px`;
    return style;
}

function noteKindClass(note: CanvasAnnotation): string | null {
    return note.kind ? `kind-${note.kind.replace(/[^a-zA-Z0-9_-]/g, "")}` : null;
}

watch(layoutKey, () => {
    active.value = null;
    pendingView = null;
    followFit = true;
    clearHover();
    applyFit(bounds.value);
    scheduleViewSave();
});

watch(camera, () => {
    clearHover();
    scheduleViewSave();
});
watch(active, scheduleViewSave);
watch(panMode, () => {
    clearHover();
    postPickModeAll();
});

// A reload (new bust) keeps the camera and waits for a frame to load again
// before the studio clears its loading overlay.
watch(
    () => props.bust,
    () => {
        frameLoaded = false;
        clearHover();
    },
);

function onResize(): void {
    if (applyPendingView()) return;
    if (followFit) applyFit(bounds.value);
    scheduleViewSave();
}

onMounted(() => {
    pendingView = readSavedView();
    observer = new ResizeObserver(onResize);
    if (viewportEl.value) observer.observe(viewportEl.value);
    window.addEventListener("message", onMessage);
    window.addEventListener("keydown", onKey);
    viewportNode = viewportEl.value;
    if (viewportNode) {
        viewportNode.addEventListener("gesturestart", onGestureStart);
        viewportNode.addEventListener("gesturechange", onGestureChange);
        viewportNode.addEventListener("gestureend", onGestureEnd);
    }
    applyPendingView();
});

onBeforeUnmount(() => {
    flushViewSave();
});

onUnmounted(() => {
    observer?.disconnect();
    observer = null;
    window.removeEventListener("message", onMessage);
    window.removeEventListener("keydown", onKey);
    if (viewportNode) {
        viewportNode.removeEventListener("gesturestart", onGestureStart);
        viewportNode.removeEventListener("gesturechange", onGestureChange);
        viewportNode.removeEventListener("gestureend", onGestureEnd);
        viewportNode = null;
    }
    frames.clear();
});
</script>

<style lang="scss" scoped>
.design-canvas {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: var(--bg);
}

.canvas-bar {
    position: absolute;
    top: 0.6rem;
    left: 0.6rem;
    z-index: 25;
    display: flex;
    align-items: center;
}

.canvas-bar-toggle {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    max-width: calc(100vw - 1.2rem);
    padding: 0.3rem 0.55rem 0.3rem 0.35rem;
    border: 1px solid var(--border);
    border-radius: 0.55rem;
    background: var(--raised);
    box-shadow: 0 0.35rem 1.2rem color-mix(in srgb, #000 16%, transparent);
    color: var(--text);
    font: inherit;
    font-size: 0.78rem;
    cursor: pointer;

    &:hover {
        background: color-mix(in srgb, var(--raised) 85%, var(--text));
    }

    &:focus-visible {
        outline: 2px solid var(--hz-3);
        outline-offset: 2px;
    }
}

.canvas-bar-count {
    display: inline-grid;
    place-items: center;
    min-width: 1.4rem;
    padding: 0.1rem 0.35rem;
    border-radius: 0.35rem;
    background: var(--action);
    color: var(--muted);
    font-size: 0.7rem;
    font-weight: 600;
}

.canvas-bar-current {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
}

.canvas-bar-chevron {
    flex-shrink: 0;
    width: 0.9rem;
    height: 0.9rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
    transition: transform 0.15s ease;
}

.canvas-bar-toggle[aria-expanded="true"] .canvas-bar-chevron {
    transform: rotate(180deg);
}

.canvas-scrim {
    position: absolute;
    inset: 0;
    z-index: 15;
    background: rgb(0 0 0 / 0.35);
}

.canvas-nav {
    display: none;
    position: absolute;
    z-index: 20;
    top: 3.15rem;
    left: 0.6rem;
    flex-direction: column;
    gap: 1px;
    width: max-content;
    max-width: min(16rem, calc(100% - 1.2rem));
    max-height: 60%;
    overflow-y: auto;
    padding: 0.4rem 0.65rem 0.5rem 0.45rem;
    border: 1px solid var(--border);
    border-radius: 0.65rem;
    background: var(--raised);
    box-shadow: 0 1.8rem 4rem rgb(0 0 0 / 0.5);

    &[data-open="true"] {
        display: flex;
    }
}

.canvas-nav-group {
    flex-shrink: 0;
    margin: 0.15rem 0 0.2rem;
    padding: 0 0.45rem;
    color: var(--muted);
    font-size: 0.64rem;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
}

.canvas-nav-item {
    display: block;
    flex-shrink: 0;
    width: 100%;
    padding: 0.25rem 0.45rem;
    overflow: hidden;
    border: none;
    border-radius: 0.4rem;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 0.78rem;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }

    &.active {
        background: color-mix(in srgb, var(--accent) 22%, transparent);
        color: var(--hz-2);
    }

    &:focus-visible {
        outline: 2px solid var(--hz-3);
        outline-offset: 2px;
    }
}

.canvas-viewport {
    position: absolute;
    inset: 0;
    overflow: hidden;
    touch-action: none;
    user-select: none;

    &.pan-mode {
        cursor: grab;

        &:active {
            cursor: grabbing;
        }
    }
}

.canvas-stage {
    position: absolute;
    top: 0;
    left: 0;
    transform-origin: 0 0;
    will-change: transform;
}

.artboard {
    position: absolute;
    background: #fff;
    box-shadow: 0 0.5rem 1.6rem color-mix(in srgb, #000 22%, transparent);

    &.active {
        outline: 2px solid var(--hz-3);
    }
}

.artboard-title {
    position: absolute;
    left: 0;
    bottom: 100%;
    padding-bottom: 0.4rem;
    transform-origin: left bottom;
    color: var(--muted);
    font-size: 0.72rem;
    font-weight: 600;
    line-height: 1.2;
    white-space: nowrap;
}

.artboard-frame {
    display: block;
    width: 100%;
    height: 100%;
    border: none;
    background: #fff;
}

.canvas-note {
    position: absolute;
    // The stage has no width of its own, so shrink-to-fit would wrap every
    // note at its longest word; a note only wraps when `w` or `maxW` caps it.
    width: max-content;
    margin: 0;
    color: var(--muted);
    font-size: 14px;
    line-height: 1.4;
    white-space: pre-wrap;

    &.kind-title1 {
        color: var(--text);
        font-family: var(--display);
        font-size: 32px;
        font-weight: 600;
        line-height: 1.2;
    }
}

.pan-overlay {
    position: absolute;
    inset: 0;
    cursor: grab;
}

.pick-hover {
    position: absolute;
    z-index: 1;
    box-sizing: border-box;
    border: 1px solid var(--accent);
    pointer-events: none;
}

.canvas-controls {
    position: absolute;
    right: 0.75rem;
    bottom: 0.75rem;
    display: flex;
    align-items: center;
    gap: 0.1rem;
    padding: 0.2rem;
    border: 1px solid var(--border);
    border-radius: 0.55rem;
    background: var(--raised);
    box-shadow: 0 0.35rem 1.2rem color-mix(in srgb, #000 16%, transparent);
}

.canvas-action {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 1.75rem;
    height: 1.75rem;
    border: none;
    border-radius: 0.4rem;
    background: none;
    color: var(--muted);
    cursor: pointer;

    &:hover {
        background: var(--hover);
        color: var(--text);
    }

    &.active {
        background: color-mix(in srgb, var(--accent) 22%, transparent);
        color: var(--hz-2);
    }

    .icon {
        width: 0.95rem;
        height: 0.95rem;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
}

.zoom-readout {
    min-width: 2.6rem;
    text-align: center;
    color: var(--muted);
    font-size: 0.72rem;
    font-variant-numeric: tabular-nums;
}

@media (prefers-reduced-motion: reduce) {
    .canvas-bar-chevron {
        transition: none;
    }

    .canvas-stage {
        will-change: auto;
    }
}
</style>
