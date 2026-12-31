/**
 * Structural interfaces matching Cloudflare Workers D1, R2, and ExecutionContext
 * bindings so production Workers and offline unit tests share one strict contract.
 */

export interface D1MetaLike {
  changes?: number;
  last_row_id?: number;
  duration?: number;
}

export interface D1ResultLike<T = Record<string, unknown>> {
  results: T[];
  success: boolean;
  meta: D1MetaLike;
}

export interface D1PreparedStatementLike {
  bind(...values: unknown[]): D1PreparedStatementLike;
  first<T = Record<string, unknown>>(): Promise<T | null>;
  all<T = Record<string, unknown>>(): Promise<D1ResultLike<T>>;
  run(): Promise<D1ResultLike<Record<string, unknown>>>;
}

export interface D1DatabaseLike {
  prepare(query: string): D1PreparedStatementLike;
  batch<T = Record<string, unknown>>(
    statements: D1PreparedStatementLike[],
  ): Promise<D1ResultLike<T>[]>;
}

export interface R2HttpMetadataLike {
  contentType?: string;
}

export interface R2ChecksumsLike {
  sha256?: ArrayBuffer;
}

export interface R2PutOptionsLike {
  httpMetadata?: R2HttpMetadataLike;
  customMetadata?: Record<string, string>;
  sha256?: string | ArrayBuffer;
}

export interface R2ObjectLike {
  key: string;
  size: number;
  etag?: string;
  checksums?: R2ChecksumsLike;
  customMetadata?: Record<string, string>;
}

export interface R2BucketLike {
  put(
    key: string,
    value: ReadableStream<Uint8Array> | ArrayBuffer | ArrayBufferView | string | null,
    options?: R2PutOptionsLike,
  ): Promise<R2ObjectLike | null>;
  head(key: string): Promise<R2ObjectLike | null>;
  delete(keys: string | string[]): Promise<void>;
}

export interface ExecutionContextLike {
  waitUntil(promise: Promise<unknown>): void;
}

export type FetchLike = (
  input: string | URL | Request,
  init?: RequestInit,
) => Promise<Response>;

export interface Env {
  DB: D1DatabaseLike;
  STAGING_BUCKET: R2BucketLike;
  PUBLIC_CATALOG?: Pick<R2BucketLike, "head"> & {
    get(key: string): Promise<(R2ObjectLike & { body: ReadableStream<Uint8Array> }) | null>;
  };

  // Non-secret vars from wrangler.jsonc
  GITHUB_REPO?: string;
  GITHUB_BASE_BRANCH?: string;
  MIN_ACCOUNT_AGE_DAYS?: string;
  JWT_TTL_SECONDS?: string;
  REFRESH_TTL_SECONDS?: string;
  DOWNLOAD_FLUSH_THRESHOLD?: string;
  DOWNLOAD_FLUSH_INTERVAL_MS?: string;
  MAX_SUBMISSION_BYTES?: string;
  UPLOAD_TOKEN_TTL_SECONDS?: string;

  // Secrets provisioned via `wrangler secret put`
  JWT_SIGNING_KEY: string;
  UPVOTE_PEPPER: string;
  UPLOAD_TOKEN_SECRET: string;
  GITHUB_OAUTH_CLIENT_ID?: string;
  GITHUB_OAUTH_CLIENT_SECRET?: string;
  DISCORD_OAUTH_CLIENT_ID?: string;
  DISCORD_OAUTH_CLIENT_SECRET?: string;
  GITHUB_APP_TOKEN?: string;
}

export type OAuthProvider = "github" | "discord";
export type AddonKind = "pack" | "extension";

export interface AppOptions {
  nowMs?: () => number;
  fetchImpl?: FetchLike;
}

export function jsonResponse(
  body: unknown,
  status = 200,
  extraHeaders?: Record<string, string>,
): Response {
  const headers = new Headers({
    "Content-Type": "application/json; charset=utf-8",
    "X-Content-Type-Options": "nosniff",
  });
  if (extraHeaders) {
    for (const [key, value] of Object.entries(extraHeaders)) {
      headers.set(key, value);
    }
  }
  return new Response(JSON.stringify(body), { status, headers });
}

export function errorResponse(
  status: number,
  error: string,
  detail?: string,
  extra?: Record<string, unknown>,
  extraHeaders?: Record<string, string>,
): Response {
  const payload: Record<string, unknown> = { error };
  if (detail !== undefined) {
    payload["detail"] = detail;
  }
  if (extra) {
    for (const [k, v] of Object.entries(extra)) {
      payload[k] = v;
    }
  }
  return jsonResponse(payload, status, {
    "Cache-Control": "no-store",
    ...extraHeaders,
  });
}
