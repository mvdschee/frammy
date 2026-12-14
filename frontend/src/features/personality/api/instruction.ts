// Types and endpoints for the user's system instruction and the gather/apply
// flow: the instruction lives in the account settings document; the gather
// call revises it from the account's memory files. Backend:
// src/services/web/handlers/instruction.rs.
import { request } from "@/shared/utils";
import type { UserSettingsDto } from "@/features/settings/api/userSettings";

// --- Wire shapes (mirror the core models) ---

export type DiffStatus = "same" | "added" | "removed" | "changed";

export interface DiffRowDto {
    status: DiffStatus;
    // Present on same/removed/changed rows: the line in the stored
    // instruction.
    old?: string | null;
    // Present on same/added/changed rows: the line in the proposal.
    new?: string | null;
}

export interface GatherResponseDto {
    proposal: string;
    rows: DiffRowDto[];
}

// The review's outcome: the instruction composed from the accepted lines.
export interface ApplyPayload {
    instruction: string;
}

// --- Gather / apply ---

// Asks the model to revise the instruction from the memory files; the reply
// comes back as a line diff for review.
export async function gatherInstruction(): Promise<GatherResponseDto> {
    return request("/user/instruction/gather", { method: "POST" });
}

// Stores the composed instruction. Returns the updated account settings
// document.
export function applyInstruction(payload: ApplyPayload): Promise<UserSettingsDto> {
    return request("/user/instruction/apply", {
        method: "POST",
        body: JSON.stringify(payload),
    });
}
