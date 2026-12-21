import type { Case, capture } from "./index.js";

export interface Instrument {
  /** Use this wrapper on one client with non-streaming JSON requests. */
  fetch(send?: typeof globalThis.fetch): typeof globalThis.fetch;
  /** Detach and optionally attach the final value consumed by the application. */
  finish(application?: unknown): ReturnType<typeof capture>;
}

export declare function instrument(task: Case, options?: {replicate?: number}): Instrument;
