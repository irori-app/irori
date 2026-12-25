import type { DownloadCounter } from "./downloads.ts";
import type { Env } from "./types.ts";
import { jsonResponse } from "./types.ts";

interface MetricsRow {
  addon_id: string;
  downloads: number;
  upvotes: number;
}

export interface PackMetricsEntry {
  downloads: number;
  upvotes: number;
}

export interface MetricsSnapshotResponse {
  generated_at: number;
  packs: Record<string, PackMetricsEntry>;
}

/**
 * `GET /v1/metrics.json`
 *
 * Returns an unsigned snapshot compatible with `crates/packs/src/catalog/metrics.rs`
 * (`MetricsSnapshot { generated_at, packs }`), cached at the edge for 60 seconds
 * so clients merge counts without invalidating the Ed25519-signed `catalog.json`.
 */
export async function handleGetMetrics(
  env: Env,
  counter: DownloadCounter,
  nowMs: number,
): Promise<Response> {
  const result = await env.DB.prepare(
    "SELECT addon_id, downloads, upvotes FROM addon_metrics ORDER BY addon_id ASC",
  ).all<MetricsRow>();

  const packs: Record<string, PackMetricsEntry> = {};
  for (const row of result.results) {
    packs[row.addon_id] = {
      downloads: Number(row.downloads) || 0,
      upvotes: Number(row.upvotes) || 0,
    };
  }

  // Merge any in-isolate unflushed download deltas without triggering an extra D1 write.
  for (const [addonId, delta] of counter.getPendingSnapshot()) {
    const existing = packs[addonId];
    if (existing) {
      existing.downloads += delta;
    } else {
      packs[addonId] = { downloads: delta, upvotes: 0 };
    }
  }

  const payload: MetricsSnapshotResponse = {
    generated_at: Math.floor(nowMs / 1000),
    packs,
  };

  return jsonResponse(payload, 200, {
    "Cache-Control": "public, max-age=60",
  });
}
