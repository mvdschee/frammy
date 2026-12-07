<template>
    <div ref="root" class="horizon">
        <div class="horizon-glow" aria-hidden="true">
            <div class="horizon-box" :style="box?.style">
                <div class="horizon-field">
                    <canvas
                        v-for="(_, i) in bands"
                        :key="i"
                        :ref="(el) => setCanvas(i, el)"
                        :style="{ width: `${grid.w * pixelSize}px`, height: `${grid.h * pixelSize}px` }"
                    />
                </div>
            </div>
        </div>
        <div class="horizon-content">
            <slot />
        </div>
    </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

type Side = "top" | "right" | "bottom" | "left";
type Band = { cx: number; cy: number; outer: number; f: number };
type Box = { W: number; H: number; style: Record<string, string> };

// Static pixel horizon, ported from the Horizon design system. The light sits on one edge of a
// W x H box; each band edge is the limb of a huge disc, dithered onto a coarse grid with a 4x4
// Bayer matrix. Colors come from the --hz-* theme vars.

/** The band field overhangs its box by this much on every side. */
const FIELD_PAD = 60;
/** Each canvas overhangs the field by this much. */
const CANVAS_PAD = 48;
/** The box never gets deeper than this share of its length. */
const MAX_DEPTH_RATIO = 0.75;

// Left, middle and right height of each band edge (share of H), and its falloff width.
const EDGES = [
    { y: [0.975, 0.965, 0.93], f: 0.07 },
    { y: [0.955, 0.94, 0.88], f: 0.05 },
    { y: [0.935, 0.915, 0.83], f: 0.05 },
    { y: [0.915, 0.89, 0.77], f: 0.05 },
    { y: [0.89, 0.855, 0.69], f: 0.07 },
    { y: [0.85, 0.8, 0.58], f: 0.1 },
    { y: [0.78, 0.71, 0.42], f: 0.18 },
];

const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

const fitCircle = (x1: number, y1: number, x2: number, y2: number, x3: number, y3: number) => {
    const d = 2 * (x1 * (y2 - y3) + x2 * (y3 - y1) + x3 * (y1 - y2));
    const s1 = x1 * x1 + y1 * y1;
    const s2 = x2 * x2 + y2 * y2;
    const s3 = x3 * x3 + y3 * y3;
    const ux = (s1 * (y2 - y3) + s2 * (y3 - y1) + s3 * (y1 - y2)) / d;
    const uy = (s1 * (x3 - x2) + s2 * (x1 - x3) + s3 * (x2 - x1)) / d;
    return { ux, uy, R: Math.hypot(x1 - ux, y1 - uy) };
};

/** The seven band discs for a W x H box, in field coordinates. */
const computeBands = (
    W: number,
    H: number,
    { density, offset, bend }: { density: number; offset: number; bend: number },
): Band[] => {
    W = Math.max(W, 1);
    H = Math.max(H, 1);
    const k = 0.5 + density;
    const sq = (v: number) => H - (1 - v) * H * k + offset * H;

    return EDGES.map((e) => {
        const yl = sq(e.y[0]);
        const yr = sq(e.y[2]);
        const chord = (yl + yr) / 2;
        const sag = Math.max((sq(e.y[1]) - chord) * bend, W / 80);
        const c = fitCircle(0, yl, W / 2, chord + sag, W, yr);
        const f = e.f * H * (0.4 + 0.6 * density);
        return { cx: c.ux + FIELD_PAD, cy: c.uy + FIELD_PAD, outer: c.R + f / 2, f };
    });
};

/** The box that holds the bands inside an element, turned so the light faces `side`. */
const orient = (elW: number, elH: number, side: Side, depth: number): Box => {
    const vertical = side === "left" || side === "right";
    const L = vertical ? elH : elW;
    const share = (vertical ? elW : elH) * Math.min(1, Math.max(0.1, depth));
    const D = Math.round(Math.min(share, L * MAX_DEPTH_RATIO));
    const base = { width: `${L}px`, height: `${D}px` };

    if (side === "top") return { W: L, H: D, style: { ...base, left: "0px", top: "0px", transform: "scaleY(-1)" } };
    if (side === "right")
        return {
            W: L,
            H: D,
            style: {
                ...base,
                left: `${elW - D / 2 - L / 2}px`,
                top: `${elH / 2 - D / 2}px`,
                transform: "rotate(-90deg)",
            },
        };
    if (side === "left")
        return {
            W: L,
            H: D,
            style: { ...base, left: `${D / 2 - L / 2}px`, top: `${elH / 2 - D / 2}px`, transform: "rotate(90deg)" },
        };
    // Anchored to the bottom edge, so a rounded clientHeight never leaves a gap under the box.
    return { W: L, H: D, style: { ...base, left: "0px", bottom: "0px" } };
};

/** Canvas size in grid cells for a box, at `px` CSS pixels per cell. */
const gridSize = (box: Box, px: number) => ({
    w: Math.ceil((box.W + 2 * FIELD_PAD + 2 * CANVAS_PAD) / px),
    h: Math.ceil((box.H + 2 * FIELD_PAD + 2 * CANVAS_PAD) / px),
});

const hexRgb = (hex: string) => {
    const n = parseInt(hex.replace("#", ""), 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};

/** Paints one band onto a canvas sized by gridSize, one canvas pixel per grid cell. */
const drawPixelBand = (canvas: HTMLCanvasElement, band: Band, hex: string, px: number) => {
    const { width: w, height: h } = canvas;
    const ctx = canvas.getContext("2d");
    if (!ctx || !w || !h) return;

    const img = ctx.createImageData(w, h);
    const d = img.data;
    const [r, g, b] = hexRgb(hex);
    const cx = band.cx + CANVAS_PAD;
    const cy = band.cy + CANVAS_PAD;
    const f = Math.max(band.f, px * 3);

    for (let y = 0, o = 0; y < h; y++) {
        const dy = (y + 0.5) * px - cy;
        const dy2 = dy * dy;
        const row = (y & 3) << 2;
        for (let x = 0; x < w; x++, o += 4) {
            const dx = (x + 0.5) * px - cx;
            const c = (band.outer - Math.sqrt(dx * dx + dy2)) / f;
            if (c <= 0 || c < (BAYER[row + (x & 3)] + 0.5) / 16) continue;
            d[o] = r;
            d[o + 1] = g;
            d[o + 2] = b;
            d[o + 3] = 255;
        }
    }
    ctx.putImageData(img, 0, 0);
};

const props = withDefaults(
    defineProps<{
        side?: Side;
        depth?: number;
        density?: number;
        offset?: number;
        bend?: number;
        pixelSize?: number;
    }>(),
    { side: "bottom", depth: 1, density: 0.5, offset: 0, bend: 1, pixelSize: 4 },
);

const root = ref<HTMLElement>();
const size = ref({ w: 0, h: 0 });
const canvases = new Map<number, HTMLCanvasElement>();

const setCanvas = (i: number, el: unknown) => {
    if (el) canvases.set(i, el as HTMLCanvasElement);
};

const box = computed(() => (size.value.w ? orient(size.value.w, size.value.h, props.side, props.depth) : null));
const bands = computed(() => (box.value ? computeBands(box.value.W, box.value.H, props) : []));
const grid = computed(() => (box.value ? gridSize(box.value, props.pixelSize) : { w: 0, h: 0 }));

const draw = () => {
    if (!root.value) return;
    const style = getComputedStyle(root.value);
    bands.value.forEach((band, i) => {
        const canvas = canvases.get(i);
        if (!canvas) return;
        canvas.width = grid.value.w;
        canvas.height = grid.value.h;
        drawPixelBand(canvas, band, style.getPropertyValue(`--hz-${i + 1}`).trim(), props.pixelSize);
    });
};

watch([bands, grid], draw, { flush: "post" });

let observer: ResizeObserver | undefined;

onMounted(() => {
    observer = new ResizeObserver(() => {
        if (root.value) size.value = { w: root.value.clientWidth, h: root.value.clientHeight };
    });
    if (root.value) observer.observe(root.value);
});

onBeforeUnmount(() => observer?.disconnect());
</script>

<style lang="scss" scoped>
.horizon {
    position: relative;
    overflow: hidden;
    background: var(--hz-7);
}

.horizon-glow {
    position: absolute;
    inset: 0;
    overflow: hidden;
    pointer-events: none;
}

.horizon-box {
    position: absolute;
    overflow: hidden;
}

.horizon-field {
    position: absolute;
    inset: -60px;
    overflow: hidden;
    background: var(--hz-0);

    canvas {
        position: absolute;
        top: -48px;
        left: -48px;
        max-width: none;
        image-rendering: pixelated;
    }
}

.horizon-content {
    position: relative;
}
</style>
