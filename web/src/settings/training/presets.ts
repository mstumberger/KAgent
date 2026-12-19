// The configs a run starts from (training.md section 15): the usual one, and the tiny one of the first-use path.
import type { Overview, RunConfig } from "./api";

export function defaults(view: Overview): RunConfig {
  const first = view.students.find((s) => s.offered && !s.student.tiny && s.fit === "fits") ?? view.students.find((s) => s.offered && !s.student.tiny);
  return {
    name: "rust-coder",
    language: "rust",
    sources: ["taxonomy"],
    code: [],
    codeShare: 0,
    datasets: [],
    teacher: view.settings.defaultTeacher,
    budget: { samples: 300, maxUsd: null, maxRequests: null, requestsPerMinute: 30, concurrency: 2 },
    student: first?.student.id ?? "",
    when: "window",
    seed: 1,
    tryPipeline: false,
  };
}

/** The tiny run of the first-use path: 20 samples, the smallest base, never offered. */
export function pipelineTry(view: Overview): RunConfig {
  const tiny = view.students.find((s) => s.student.tiny && s.offered) ?? view.students.find((s) => s.offered);
  return { ...defaults(view), name: "pipeline-test", budget: { samples: 20, maxUsd: null, maxRequests: 60, requestsPerMinute: 30, concurrency: 2 }, student: tiny?.student.id ?? "", when: "now", tryPipeline: true };
}

