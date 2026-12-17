// Opening a memory the agent wrote or a page captured marks it reviewed (memory.md section 3); an edit makes it the owner's.
// Shared by Settings -> Memory and the project's memory folder on Settings -> Projects.
import { memoryApi, type MemoryView } from "./client";
import { needsReview } from "./shared";

export function markSeen(m: MemoryView, patch: (m: MemoryView) => void, report: (text: string, failed?: boolean) => void): void {
  if (needsReview(m) && m.source === "agent") {
    memoryApi.update(m.name, { reviewed: true }).then(patch, (e: unknown) => report(`${m.name} could not be marked reviewed: ${e instanceof Error ? e.message : String(e)}`, true));
  }
}
