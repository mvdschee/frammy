<template>
    <div class="auth-page">
        <section class="pane left">
            <div class="brand">
                <img class="brand-mark" src="/logo.png" alt="" width="32" height="32" />
                <span class="brand-name">{{ t("app.title") }}</span>
            </div>

            <div class="auth-body">
                <h1 class="headline">{{ headline }}</h1>
                <p class="subtitle">{{ subtitle }}</p>
                <slot />
            </div>
        </section>

        <aside class="pane right">
            <Horizon class="panel" :depth="0.65">
                <div class="panel-copy">
                    <p class="panel-title">{{ t("auth.panelTitle") }}</p>
                    <p class="panel-body">{{ t("auth.panelBody") }}</p>
                    <ul class="chips">
                        <li class="chip">
                            <svg class="chip-icon" viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M12 3 5 5.7v5.5c0 4.2 2.8 7.3 7 8.8 4.2-1.5 7-4.6 7-8.8V5.7L12 3Z" />
                                <path d="m9 11.8 2.2 2.2 4.2-4.4" />
                            </svg>
                            {{ t("auth.chipKeys") }}
                        </li>
                        <li class="chip">
                            <svg class="chip-icon" viewBox="0 0 24 24" aria-hidden="true">
                                <circle cx="12" cy="12" r="3.2" />
                                <path
                                    d="M12 2.8v2.4M12 18.8v2.4M2.8 12h2.4M18.8 12h2.4M5.5 5.5l1.7 1.7M16.8 16.8l1.7 1.7M18.5 5.5l-1.7 1.7M7.2 16.8l-1.7 1.7"
                                />
                            </svg>
                            {{ t("auth.chipModel") }}
                        </li>
                        <li class="chip">
                            <svg class="chip-icon" viewBox="0 0 24 24" aria-hidden="true">
                                <circle cx="9" cy="9" r="2.7" />
                                <path d="M3.6 19.2c.4-3 2.4-4.8 5.4-4.8s5 1.8 5.4 4.8" />
                                <path d="M15.8 8.4a2.6 2.6 0 0 1 0 5" />
                                <path d="M17 14.2c2 .6 3.2 2.2 3.5 4.6" />
                            </svg>
                            {{ t("auth.chipInvite") }}
                        </li>
                    </ul>
                </div>
            </Horizon>
        </aside>
    </div>
</template>

<script lang="ts" setup>
import { t } from "@/i18n";
import Horizon from "@/shared/components/Horizon.vue";

defineProps<{
    headline: string;
    subtitle: string;
}>();
</script>

<style lang="scss" scoped>
.auth-page {
    height: var(--app-height, 100dvh);
    display: flex;
    background: var(--bg);
}

.pane.left {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    padding: 1.6rem 2.4rem;
}

.brand {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    font-family: var(--display);
    font-size: 1.45rem;
    line-height: 1;
}

.brand-mark {
    width: 1.7rem;
    height: 1.7rem;
    border-radius: 0.45rem;
}

.brand-name {
    transform: translateY(-0.04em);
}

.auth-body {
    flex: 1;
    width: 100%;
    max-width: 25rem;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    justify-content: center;
    padding: 1.5rem 0 4rem;

    :deep(.auth-form) {
        display: flex;
        flex-direction: column;
        gap: 0.9rem;
    }

    :deep(.field) {
        display: flex;
        flex-direction: column;
        gap: 0.35rem;
        font-size: 0.85rem;
        color: var(--muted);

        input {
            background: var(--raised);
            border: 1px solid var(--border);
            color: var(--text);
            padding: 0.65rem 0.8rem;
            font: inherit;
            // 16px keeps iOS Safari from zooming the viewport on focus
            font-size: 1rem;
            border-radius: 0.5rem;
            outline: none;
            transition:
                border-color 0.15s ease-out,
                box-shadow 0.15s ease-out;

            &:focus {
                border-color: var(--accent);
                box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 28%, transparent);
            }
        }
    }

    :deep(.field-head) {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 1rem;

        label {
            cursor: pointer;
        }
    }

    :deep(.primary) {
        background: var(--accent);
        color: var(--text);
        border: none;
        padding: 0.65rem 0.9rem;
        font: inherit;
        font-weight: 600;
        cursor: pointer;
        border-radius: 0.5rem;
        transition: filter 0.15s ease-out;

        &:hover:not(:disabled) {
            filter: brightness(1.08);
        }

        &:active:not(:disabled) {
            filter: brightness(0.92);
        }

        &:disabled {
            opacity: 0.6;
            cursor: default;
        }
    }

    :deep(.link) {
        border: none;
        background: none;
        color: var(--hz-2);
        font: inherit;
        font-size: 0.85rem;
        cursor: pointer;
        text-decoration: underline;
        text-underline-offset: 2px;
        padding: 0;
        align-self: flex-start;

        &:hover {
            color: var(--text);
        }
    }

    :deep(.link.center) {
        align-self: center;
    }

    :deep(.legal) {
        color: var(--muted);
        font-size: 0.75rem;
        margin: 1.1rem 0 0;
        text-align: center;
    }

    :deep(.note) {
        color: var(--muted);
        font-size: 0.8rem;
        margin: 1.1rem 0 0;
        text-align: center;
    }
}

.headline {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2.5rem;
    line-height: 1.15;
    margin: 0 0 0.5rem;
}

.subtitle {
    color: var(--muted);
    font-size: 0.9rem;
    margin: 0 0 1.8rem;
}

/* Horizon panel, inset with rounded corners.
   The glow rises from the bottom edge; the copy sits in the dark sky above it. */
.pane.right {
    width: 46%;
    margin: 1.4rem 1.4rem 1.4rem 0;
}

.panel {
    height: 100%;
    border-radius: 1rem;
    border: 1px solid var(--border);
}

.panel-copy {
    padding: 2.5rem;
    max-width: 32rem;
}

.panel-title {
    font-family: var(--display);
    font-weight: 400;
    font-size: 2.5rem;
    line-height: 1.15;
    margin: 0 0 0.65rem;
}

.panel-body {
    color: var(--muted);
    font-size: 0.9rem;
    margin: 0;
    // Own measure, so "walled garden." never wraps the last line alone.
    max-width: 26rem;
}

.chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    list-style: none;
    margin: 1.4rem 0 0;
    padding: 0;
}

.chip {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    padding: 0.45rem 0.85rem;
    border: 1px solid var(--border);
    border-radius: 999px;
    color: var(--text);
    font-size: 0.85rem;
    line-height: 1.2;
    white-space: nowrap;
}

.chip-icon {
    width: 1.05rem;
    height: 1.05rem;
    flex-shrink: 0;
    fill: none;
    stroke: var(--hz-2);
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
}

@media all and (min-width: variables.$xl + 0.02px) {
    .auth-body {
        padding-bottom: 13rem;
    }
}

@media all and (max-width: variables.$xl) {
    .pane.right {
        display: none;
    }
}

@media all and (max-width: variables.$s) {
    .pane.left {
        padding: 1.4rem 1.2rem;
    }

    .headline {
        font-size: 2.1rem;
    }
}
</style>
