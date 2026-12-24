// Folds the rounds of one assistant reply (persisted messages or live
// StreamRounds) into a single turn: the activity trace the user can expand,
// the final answer that stays visible, and the files shared along the way.
import type { Message, ToolCall } from "@/features/chat/api/chat";
import type { StreamRound } from "@/features/chat/composables/useChat";

export type TraceStep =
    | { kind: "thinking"; id: string; text: string }
    | { kind: "commentary"; id: string; text: string }
    | { kind: "tool"; id: string; call: ToolCall; running: boolean };

export interface SharedFile {
    id: string;
    path: string;
}

export interface TurnModel {
    trace: TraceStep[];
    output: string;
    sharedFiles: SharedFile[];
}

interface RoundParts {
    reasoning: string;
    content: string;
    toolCalls: ToolCall[];
    // The round's tool calls are executing (live only).
    running?: boolean;
    // The round is still producing or running a tool call, so its text is
    // commentary, not the final answer (live only).
    toolBusy?: boolean;
}

export function parseToolCalls(json: string | null): ToolCall[] {
    if (!json) return [];
    try {
        const parsed: unknown = JSON.parse(json);
        return Array.isArray(parsed) ? (parsed as ToolCall[]) : [];
    } catch {
        return [];
    }
}

function sharedFilePath(call: ToolCall): string | null {
    try {
        const path = (JSON.parse(call.arguments_json) as { path?: string }).path;
        return path || null;
    } catch {
        return null;
    }
}

function buildTurn(rounds: RoundParts[]): TurnModel {
    const trace: TraceStep[] = [];
    const sharedFiles: SharedFile[] = [];
    let output = "";

    rounds.forEach((round, index) => {
        const isLast = index === rounds.length - 1;
        const tools: ToolCall[] = [];
        for (const call of round.toolCalls) {
            if (call.name === "share_file") {
                const path = sharedFilePath(call);
                if (path) sharedFiles.push({ id: call.id, path });
            } else {
                tools.push(call);
            }
        }

        const isOutputRound = isLast && round.toolCalls.length === 0 && !round.toolBusy;

        if (round.reasoning.trim()) {
            trace.push({ kind: "thinking", id: `${index}-thinking`, text: round.reasoning });
        }
        if (round.content.trim()) {
            if (isOutputRound) output = round.content;
            else trace.push({ kind: "commentary", id: `${index}-text`, text: round.content });
        }
        tools.forEach((call, callIndex) => {
            trace.push({
                kind: "tool",
                id: `${index}-tool-${callIndex}-${call.id}`,
                call,
                running: !!round.running,
            });
        });
    });

    return { trace, output, sharedFiles };
}

function formatString(value: string, indent: string): string {
    if (!value.includes("\n")) return JSON.stringify(value);
    const lines = value.split(/\r?\n/).map((line) => JSON.stringify(line).slice(1, -1));
    return `"${lines.join(`\n${indent}`)}"`;
}

function formatValue(value: unknown, indent: string): string {
    if (typeof value === "string") return formatString(value, indent);
    if (value === null || typeof value !== "object") return JSON.stringify(value) ?? "null";
    const next = `${indent}  `;
    if (Array.isArray(value)) {
        if (value.length === 0) return "[]";
        const items = value.map((item) => `${next}${formatValue(item, next)}`);
        return `[\n${items.join(",\n")}\n${indent}]`;
    }
    const entries = Object.entries(value as Record<string, unknown>);
    if (entries.length === 0) return "{}";
    const lines = entries.map(([key, val]) => {
        if (typeof val === "string" && val.includes("\n")) {
            return `${next}${JSON.stringify(key)}:\n${next}  ${formatString(val, `${next}  `)}`;
        }
        return `${next}${JSON.stringify(key)}: ${formatValue(val, next)}`;
    });
    return `{\n${lines.join(",\n")}\n${indent}}`;
}

// Pretty JSON for display: newlines inside string values stay as real line
// breaks (indented with the value) instead of one long `\n`-escaped line.
export function prettyJson(value: unknown): string {
    return formatValue(value, "");
}

export function turnFromMessages(messages: Message[]): TurnModel {
    return buildTurn(
        messages.map((message) => ({
            reasoning: message.reasoning,
            content: message.content,
            toolCalls: parseToolCalls(message.tool_calls_json),
        })),
    );
}

export function turnFromRounds(rounds: StreamRound[], live: boolean): TurnModel {
    return buildTurn(
        rounds.map((round, index) => {
            const isLast = index === rounds.length - 1;
            return {
                reasoning: round.reasoning,
                content: round.text,
                toolCalls: round.toolCalls,
                running: live && isLast && round.toolRunning,
                toolBusy: live && isLast && round.toolRunning,
            };
        }),
    );
}
