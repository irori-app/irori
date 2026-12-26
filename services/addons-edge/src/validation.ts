import type { AddonKind, OAuthProvider } from "./types.ts";

export const DEFAULT_MAX_SUBMISSION_BYTES = 20 * 1024 * 1024; // 20 MiB
export const MAX_JSON_BODY_BYTES = 64 * 1024; // 64 KiB
export const MAX_ADDON_ID_LENGTH = 96;

const ADDON_ID_ALLOWED_RE = /^[a-z0-9._-]+$/;
const SEGMENT_BOUNDARY_RE = /^[a-z0-9]$/;
const SHA256_HEX_RE = /^[0-9a-f]{64}$/;
const VERSION_RE = /^[0-9A-Za-z][0-9A-Za-z.+_-]{0,63}$/;

/**
 * Validate a reverse-DNS Hub addon ID, matching `irori_packs::is_valid_hub_pack_id`.
 *
 * Rules:
 * - non-empty, <= 96 ASCII bytes
 * - lowercase ASCII letters, digits, `.`, `-`, `_` only
 * - no leading/trailing `.` and no `..`
 * - rejects the `local.*` draft namespace
 * - at least two dot-separated segments, each starting and ending with `[a-z0-9]`
 */
export function isValidAddonId(id: string): boolean {
  if (
    id.length === 0 ||
    id.length > MAX_ADDON_ID_LENGTH ||
    id.startsWith(".") ||
    id.endsWith(".") ||
    id.includes("..") ||
    id.startsWith("local.") ||
    !ADDON_ID_ALLOWED_RE.test(id)
  ) {
    return false;
  }
  const parts = id.split(".");
  if (parts.length < 2) {
    return false;
  }
  for (const seg of parts) {
    if (seg.length === 0) {
      return false;
    }
    const first = seg.charAt(0);
    const last = seg.charAt(seg.length - 1);
    if (!SEGMENT_BOUNDARY_RE.test(first) || !SEGMENT_BOUNDARY_RE.test(last)) {
      return false;
    }
  }
  return true;
}

export function isValidSha256Hex(value: unknown): value is string {
  return typeof value === "string" && SHA256_HEX_RE.test(value);
}

export function isValidVersion(value: unknown): value is string {
  return typeof value === "string" && VERSION_RE.test(value) && !value.includes("..");
}

export function isValidAddonKind(value: unknown): value is AddonKind {
  return value === "pack" || value === "extension";
}

export function isValidOAuthProvider(value: unknown): value is OAuthProvider {
  return value === "github" || value === "discord";
}

export function parsePositiveInt(raw: string | undefined, fallback: number): number {
  if (raw === undefined || raw.trim() === "") {
    return fallback;
  }
  const parsed = Number.parseInt(raw, 10);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : fallback;
}

export class BodyTooLargeError extends Error {
  readonly maxBytes: number;
  constructor(maxBytes: number) {
    super(`Request body exceeds ${maxBytes} byte limit`);
    this.name = "BodyTooLargeError";
    this.maxBytes = maxBytes;
  }
}

export class InvalidJsonError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "InvalidJsonError";
  }
}

/**
 * Stream and parse a bounded JSON request body without allowing unbounded
 * memory allocation on the Worker isolate.
 */
export async function parseBoundedJson(
  request: Request,
  maxBytes: number = MAX_JSON_BODY_BYTES,
): Promise<Record<string, unknown>> {
  const contentLengthHeader = request.headers.get("Content-Length");
  if (contentLengthHeader !== null) {
    const declared = Number(contentLengthHeader);
    if (Number.isFinite(declared) && declared > maxBytes) {
      throw new BodyTooLargeError(maxBytes);
    }
  }

  if (!request.body) {
    throw new InvalidJsonError("Empty request body");
  }

  const reader = request.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;

  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) {
        break;
      }
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel();
        throw new BodyTooLargeError(maxBytes);
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }

  if (total === 0) {
    throw new InvalidJsonError("Empty request body");
  }

  const combined = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    combined.set(chunk, offset);
    offset += chunk.byteLength;
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(new TextDecoder().decode(combined));
  } catch {
    throw new InvalidJsonError("Malformed JSON body");
  }

  if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new InvalidJsonError("JSON body must be an object");
  }

  return parsed as Record<string, unknown>;
}
