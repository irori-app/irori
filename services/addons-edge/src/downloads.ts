import { randomHex, sha256Hex } from "./crypto.ts";
import { extractClientIp, extractSubnetPrefix } from "./ip.ts";
import type { D1DatabaseLike, Env, ExecutionContextLike } from "./types.ts";
import { errorResponse, jsonResponse } from "./types.ts";
import { isValidAddonId, parsePositiveInt } from "./validation.ts";

const DEFAULT_FLUSH_THRESHOLD = 25;
const DEFAULT_FLUSH_INTERVAL_MS = 15_000;
const MAX_DEDUP_ENTRIES = 50_000;

export interface DownloadRecordResult {
  counted: boolean;
  shouldFlush: boolean;
  pendingTotal: number;
  day: string;
}

export function utcDayString(nowMs: number): string {
  return new Date(nowMs).toISOString().slice(0, 10);
}

/**
 * Privacy-preserving in-memory download deduplicator and D1 batcher.
 *
 * - Keeps only a volatile per-UTC-day 256-bit salt in isolate memory (never persisted).
 * - Immediately truncates client IPs to `/24` (IPv4) or `/48` (IPv6) and hashes
 *   `(dailySalt, utcDay, subnetPrefix)` with Web Crypto SHA-256.
 * - Batches D1 `addon_metrics` increments to minimize D1 write operations.
 */
export class DownloadCounter {
  private saltDay = "";
  private dailySalt = "";
  private readonly seen = new Set<string>();
  private readonly pending = new Map<string, number>();
  private pendingTotal = 0;
  private lastFlushMs = 0;
  private flushInFlight: Promise<number> | null = null;

  private ensureDailySalt(day: string): void {
    if (this.saltDay !== day || this.dailySalt.length === 0) {
      this.saltDay = day;
      // Volatile 256-bit salt lives strictly in isolate memory for one UTC day.
      this.dailySalt = randomHex(32);
      this.seen.clear();
    }
  }

  currentDay(): string {
    return this.saltDay;
  }

  getPendingSnapshot(): ReadonlyMap<string, number> {
    return new Map(this.pending);
  }

  getPendingTotal(): number {
    return this.pendingTotal;
  }

  async record(
    addonId: string,
    rawIp: string,
    nowMs: number,
    flushThreshold: number,
    flushIntervalMs: number,
  ): Promise<DownloadRecordResult | null> {
    const subnetPrefix = extractSubnetPrefix(rawIp);
    if (!subnetPrefix) {
      return null;
    }

    const day = utcDayString(nowMs);
    this.ensureDailySalt(day);

    // Hash only the coarse subnet prefix with the volatile daily salt; raw IP is discarded.
    const subnetHash = await sha256Hex(`${this.dailySalt}:${day}:${subnetPrefix}`);
    const dedupKey = `${day}:${addonId}:${subnetHash}`;

    if (this.seen.has(dedupKey)) {
      return {
        counted: false,
        shouldFlush: this.shouldFlushNow(nowMs, flushThreshold, flushIntervalMs),
        pendingTotal: this.pendingTotal,
        day,
      };
    }

    if (this.seen.size >= MAX_DEDUP_ENTRIES) {
      const oldest = this.seen.values().next().value;
      if (oldest !== undefined) {
        this.seen.delete(oldest);
      }
    }
    this.seen.add(dedupKey);

    this.pending.set(addonId, (this.pending.get(addonId) ?? 0) + 1);
    this.pendingTotal += 1;
    if (this.lastFlushMs === 0) {
      this.lastFlushMs = nowMs;
    }

    return {
      counted: true,
      shouldFlush: this.shouldFlushNow(nowMs, flushThreshold, flushIntervalMs),
      pendingTotal: this.pendingTotal,
      day,
    };
  }

  private shouldFlushNow(
    nowMs: number,
    flushThreshold: number,
    flushIntervalMs: number,
  ): boolean {
    if (this.pendingTotal === 0) {
      return false;
    }
    return (
      this.pendingTotal >= flushThreshold ||
      (this.lastFlushMs > 0 && nowMs - this.lastFlushMs >= flushIntervalMs)
    );
  }

  /**
   * Flush all buffered download counts to D1 in a single atomic batch.
   * Only `(addon_id, delta, updated_at)` ever reaches D1.
   */
  async flush(db: D1DatabaseLike, nowMs: number): Promise<number> {
    if (this.flushInFlight) {
      return this.flushInFlight;
    }
    if (this.pending.size === 0) {
      return 0;
    }

    const snapshot = Array.from(this.pending.entries());
    const drainedTotal = this.pendingTotal;
    this.pending.clear();
    this.pendingTotal = 0;

    const nowSec = Math.floor(nowMs / 1000);
    const statements = snapshot.map(([addonId, delta]) =>
      db
        .prepare(
          `INSERT INTO addon_metrics (addon_id, downloads, upvotes, updated_at)
           VALUES (?, ?, 0, ?)
           ON CONFLICT(addon_id) DO UPDATE SET
             downloads = downloads + excluded.downloads,
             updated_at = excluded.updated_at`,
        )
        .bind(addonId, delta, nowSec),
    );

    const run = (async (): Promise<number> => {
      try {
        await db.batch(statements);
        this.lastFlushMs = nowMs;
        return drainedTotal;
      } catch (err) {
        // Restore drained counts on D1 error so increments are not lost.
        for (const [addonId, delta] of snapshot) {
          this.pending.set(addonId, (this.pending.get(addonId) ?? 0) + delta);
        }
        this.pendingTotal += drainedTotal;
        console.error(
          JSON.stringify({
            message: "download batch flush failed",
            error: err instanceof Error ? err.message : String(err),
            entries: snapshot.length,
          }),
        );
        throw err;
      } finally {
        this.flushInFlight = null;
      }
    })();

    this.flushInFlight = run;
    return run;
  }
}

export async function handleDownloadCount(
  request: Request,
  env: Env,
  ctx: ExecutionContextLike,
  addonId: string,
  counter: DownloadCounter,
  nowMs: number,
): Promise<Response> {
  if (!isValidAddonId(addonId)) {
    return errorResponse(400, "invalid_addon_id", "Addon ID must use reverse-DNS format");
  }

  const clientIp = extractClientIp(request);
  if (!clientIp) {
    return errorResponse(400, "missing_client_ip", "Unable to determine client subnet");
  }

  const flushThreshold = parsePositiveInt(env.DOWNLOAD_FLUSH_THRESHOLD, DEFAULT_FLUSH_THRESHOLD);
  const flushIntervalMs = parsePositiveInt(
    env.DOWNLOAD_FLUSH_INTERVAL_MS,
    DEFAULT_FLUSH_INTERVAL_MS,
  );

  const recorded = await counter.record(
    addonId,
    clientIp,
    nowMs,
    flushThreshold,
    flushIntervalMs,
  );
  if (!recorded) {
    return errorResponse(400, "invalid_client_ip", "Client IP header is malformed");
  }

  if (recorded.shouldFlush) {
    ctx.waitUntil(counter.flush(env.DB, nowMs));
  }

  const status = request.method === "POST" ? 202 : 200;
  return jsonResponse(
    {
      addon_id: addonId,
      counted: recorded.counted,
    },
    status,
    {
      "Cache-Control": "no-store",
    },
  );
}
