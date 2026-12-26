import { Database } from "bun:sqlite";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { StreamingSha256 } from "../src/sha256.ts";
import type {
  D1DatabaseLike,
  D1PreparedStatementLike,
  D1ResultLike,
  Env,
  ExecutionContextLike,
  FetchLike,
  R2BucketLike,
  R2ObjectLike,
  R2PutOptionsLike,
} from "../src/types.ts";

const MIGRATION_SQL = readFileSync(
  resolve(import.meta.dir, "../migrations/0001_init.sql"),
  "utf-8",
);

export interface ExecutedQuery {
  sql: string;
  params: unknown[];
}

class MockD1PreparedStatement implements D1PreparedStatementLike {
  readonly sql: string;
  private boundParams: unknown[] = [];
  private readonly db: MockD1Database;

  constructor(db: MockD1Database, sql: string) {
    this.db = db;
    this.sql = sql;
  }

  bind(...values: unknown[]): D1PreparedStatementLike {
    const next = new MockD1PreparedStatement(this.db, this.sql);
    next.boundParams = values;
    return next;
  }

  getParams(): unknown[] {
    return this.boundParams;
  }

  async first<T = Record<string, unknown>>(): Promise<T | null> {
    this.db.recordQuery(this.sql, this.boundParams);
    const stmt = this.db.sqlite.query(this.sql);
    const row = stmt.get(...(this.boundParams as never[])) as T | null | undefined;
    return row ?? null;
  }

  async all<T = Record<string, unknown>>(): Promise<D1ResultLike<T>> {
    this.db.recordQuery(this.sql, this.boundParams);
    const stmt = this.db.sqlite.query(this.sql);
    const rows = stmt.all(...(this.boundParams as never[])) as T[];
    return {
      results: rows,
      success: true,
      meta: { changes: 0 },
    };
  }

  async run(): Promise<D1ResultLike<Record<string, unknown>>> {
    return this.db.executeStatement(this.sql, this.boundParams);
  }
}

export class MockD1Database implements D1DatabaseLike {
  readonly sqlite: Database;
  readonly executedQueries: ExecutedQuery[] = [];
  batchCallCount = 0;

  constructor() {
    this.sqlite = new Database(":memory:");
    this.sqlite.exec(MIGRATION_SQL);
  }

  recordQuery(sql: string, params: unknown[]): void {
    this.executedQueries.push({ sql, params: [...params] });
  }

  executeStatement<T = Record<string, unknown>>(
    sql: string,
    params: unknown[],
  ): D1ResultLike<T> {
    this.recordQuery(sql, params);
    const trimmed = sql.trim().toUpperCase();
    const stmt = this.sqlite.query(sql);
    if (trimmed.startsWith("SELECT")) {
      const rows = stmt.all(...(params as never[])) as T[];
      return { results: rows, success: true, meta: { changes: 0 } };
    }
    const info = stmt.run(...(params as never[])) as {
      changes?: number;
      lastInsertRowid?: number | bigint;
    };
    return {
      results: [],
      success: true,
      meta: {
        changes: Number(info.changes ?? 0),
        last_row_id: Number(info.lastInsertRowid ?? 0),
      },
    };
  }

  prepare(query: string): D1PreparedStatementLike {
    return new MockD1PreparedStatement(this, query);
  }

  async batch<T = Record<string, unknown>>(
    statements: D1PreparedStatementLike[],
  ): Promise<D1ResultLike<T>[]> {
    this.batchCallCount += 1;
    const out: D1ResultLike<T>[] = [];
    this.sqlite.exec("BEGIN");
    try {
      for (const raw of statements) {
        const stmt = raw as MockD1PreparedStatement;
        out.push(this.executeStatement<T>(stmt.sql, stmt.getParams()));
      }
      this.sqlite.exec("COMMIT");
    } catch (err) {
      this.sqlite.exec("ROLLBACK");
      throw err;
    }
    return out;
  }

  close(): void {
    this.sqlite.close();
  }
}

export interface StoredR2Object {
  key: string;
  size: number;
  sha256Hex: string;
  sha256Bytes: Uint8Array;
  customMetadata: Record<string, string>;
  receivedReadableStream: boolean;
  chunkCount: number;
  maxChunkBytes: number;
}

export class MockR2Bucket implements R2BucketLike {
  readonly objects = new Map<string, StoredR2Object>();
  readonly putCalls: Array<{ key: string; receivedReadableStream: boolean }> = [];
  readonly deleteCalls: string[] = [];

  async put(
    key: string,
    value: ReadableStream<Uint8Array> | ArrayBuffer | ArrayBufferView | string | null,
    options?: R2PutOptionsLike,
  ): Promise<R2ObjectLike | null> {
    const receivedReadableStream = value instanceof ReadableStream;
    this.putCalls.push({ key, receivedReadableStream });

    const hasher = new StreamingSha256();
    let size = 0;
    let chunkCount = 0;
    let maxChunkBytes = 0;

    if (value instanceof ReadableStream) {
      const reader = value.getReader();
      try {
        while (true) {
          const { done, value: chunk } = await reader.read();
          if (done) {
            break;
          }
          chunkCount += 1;
          size += chunk.byteLength;
          if (chunk.byteLength > maxChunkBytes) {
            maxChunkBytes = chunk.byteLength;
          }
          hasher.update(chunk);
        }
      } finally {
        reader.releaseLock();
      }
    } else if (typeof value === "string") {
      const bytes = new TextEncoder().encode(value);
      size = bytes.byteLength;
      chunkCount = 1;
      maxChunkBytes = bytes.byteLength;
      hasher.update(bytes);
    } else if (value instanceof ArrayBuffer) {
      const bytes = new Uint8Array(value);
      size = bytes.byteLength;
      chunkCount = 1;
      maxChunkBytes = bytes.byteLength;
      hasher.update(bytes);
    } else if (value !== null) {
      const bytes = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
      size = bytes.byteLength;
      chunkCount = 1;
      maxChunkBytes = bytes.byteLength;
      hasher.update(bytes);
    }

    const digestBytes = hasher.digest();
    let digestHex = "";
    for (let i = 0; i < digestBytes.length; i++) {
      digestHex += digestBytes[i]!.toString(16).padStart(2, "0");
    }

    const stored: StoredR2Object = {
      key,
      size,
      sha256Hex: digestHex,
      sha256Bytes: digestBytes,
      customMetadata: { ...(options?.customMetadata ?? {}) },
      receivedReadableStream,
      chunkCount,
      maxChunkBytes,
    };
    this.objects.set(key, stored);

    const checksumBuf = new ArrayBuffer(digestBytes.byteLength);
    new Uint8Array(checksumBuf).set(digestBytes);

    return {
      key,
      size,
      checksums: { sha256: checksumBuf },
      customMetadata: stored.customMetadata,
    };
  }

  async head(key: string): Promise<R2ObjectLike | null> {
    const obj = this.objects.get(key);
    if (!obj) {
      return null;
    }
    const checksumBuf = new ArrayBuffer(obj.sha256Bytes.byteLength);
    new Uint8Array(checksumBuf).set(obj.sha256Bytes);
    return {
      key: obj.key,
      size: obj.size,
      checksums: { sha256: checksumBuf },
      customMetadata: { ...obj.customMetadata },
    };
  }

  async delete(keys: string | string[]): Promise<void> {
    const list = Array.isArray(keys) ? keys : [keys];
    for (const k of list) {
      this.deleteCalls.push(k);
      this.objects.delete(k);
    }
  }
}

export class MockExecutionContext implements ExecutionContextLike {
  private readonly pending: Promise<unknown>[] = [];

  waitUntil(promise: Promise<unknown>): void {
    this.pending.push(promise);
  }

  async flushWaitUntil(): Promise<void> {
    while (this.pending.length > 0) {
      const batch = this.pending.splice(0, this.pending.length);
      await Promise.all(batch);
    }
  }
}

export function createTestEnv(
  db: MockD1Database,
  bucket: MockR2Bucket,
  overrides: Partial<Env> = {},
): Env {
  return {
    DB: db,
    STAGING_BUCKET: bucket,
    GITHUB_REPO: "irori-app/irori-addons",
    GITHUB_BASE_BRANCH: "main",
    MIN_ACCOUNT_AGE_DAYS: "7",
    JWT_TTL_SECONDS: "3600",
    REFRESH_TTL_SECONDS: "2592000",
    DOWNLOAD_FLUSH_THRESHOLD: "3",
    DOWNLOAD_FLUSH_INTERVAL_MS: "15000",
    MAX_SUBMISSION_BYTES: String(20 * 1024 * 1024),
    UPLOAD_TOKEN_TTL_SECONDS: "900",
    JWT_SIGNING_KEY: "test-jwt-signing-key-32-bytes-minimum-ok",
    UPVOTE_PEPPER: "test-upvote-pepper-secret-value-32-bytes",
    UPLOAD_TOKEN_SECRET: "test-upload-token-secret-value-32-bytes",
    GITHUB_OAUTH_CLIENT_ID: "gh-client-id",
    GITHUB_OAUTH_CLIENT_SECRET: "gh-client-secret",
    DISCORD_OAUTH_CLIENT_ID: "dc-client-id",
    DISCORD_OAUTH_CLIENT_SECRET: "dc-client-secret",
    GITHUB_APP_TOKEN: "ghp_test_submission_token",
    ...overrides,
  };
}

export interface RecordedFetchCall {
  url: string;
  method: string;
  headers: Record<string, string>;
  body: string | null;
}

export function createMockFetch(
  handler: (call: RecordedFetchCall) => Response | Promise<Response>,
): { fetchImpl: FetchLike; calls: RecordedFetchCall[] } {
  const calls: RecordedFetchCall[] = [];
  const fetchImpl: FetchLike = async (input, init) => {
    const url =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.toString()
          : input.url;
    const method = (init?.method ?? "GET").toUpperCase();
    const headers: Record<string, string> = {};
    if (init?.headers) {
      const h = new Headers(init.headers);
      h.forEach((v, k) => {
        headers[k.toLowerCase()] = v;
      });
    }
    const body = typeof init?.body === "string" ? init.body : null;
    const call: RecordedFetchCall = { url, method, headers, body };
    calls.push(call);
    return handler(call);
  };
  return { fetchImpl, calls };
}
