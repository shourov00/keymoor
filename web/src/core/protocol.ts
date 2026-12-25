import type { Outside } from "../worker/outside";
import type { Conflict } from "./types";

export type ToWorker =
  /** `page` is the name of a lock the page holds while it is open. */
  | { t: "hello"; page: string }
  | { t: "call"; n: number; method: string; args: unknown[] }
  | { t: "answer"; q: number; value: string | null }
  | { t: "input"; id: number; data: Uint8Array }
  /** So much output has been drawn. */
  | { t: "drawn"; id: number; bytes: number }
  | { t: "active" };

export type ToPage =
  | { t: "result"; n: number; value: unknown }
  | { t: "error"; n: number; name: string; message: string }
  | { t: "event"; kind: string; id: number; value: unknown }
  | { t: "output"; id: number; data: Uint8Array }
  | { t: "ask"; q: number; id: number; value: unknown }
  /** The question was settled some other way. */
  | { t: "asked"; q: number };

export type Place = { files: number; path: string } | { outside: Outside };
export interface TransferRequest { from: Place; to: Place; conflict: Conflict }
