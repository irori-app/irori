import { authenticateRequest } from "./auth.ts";
import { deriveIdentityHmac } from "./crypto.ts";
import type { Env } from "./types.ts";
import { errorResponse, jsonResponse } from "./types.ts";
import { isValidAddonId } from "./validation.ts";

interface UpvoteCountRow {
  upvotes: number;
}

/**
 * `POST /v1/upvotes/:id` and `DELETE /v1/upvotes/:id`
 *
 * Requires a verified OAuth JWT (account age >= 7 days). Computes
 * `HMAC-SHA256(UPVOTE_PEPPER, provider + ":" + provider_user_id)` and persists
 * only the HMAC in D1 (`addon_upvotes`), updating `addon_metrics.upvotes`
 * atomically and idempotently in a single D1 batch transaction.
 */
export async function handleUpvoteMutation(
  request: Request,
  env: Env,
  addonId: string,
  nowSec: number,
): Promise<Response> {
  if (!isValidAddonId(addonId)) {
    return errorResponse(400, "invalid_addon_id", "Addon ID must use reverse-DNS format");
  }

  const auth = await authenticateRequest(request, env, nowSec);
  if (!auth.ok) {
    return auth.response;
  }

  // Raw provider user ID is hashed with UPVOTE_PEPPER and never written to D1.
  const voterHmac = await deriveIdentityHmac(
    env.UPVOTE_PEPPER,
    auth.user.provider,
    auth.user.sub,
  );

  if (request.method === "POST") {
    const results = await env.DB.batch([
      env.DB.prepare(
        `INSERT OR IGNORE INTO addon_upvotes (addon_id, voter_hmac, created_at)
         VALUES (?, ?, ?)`,
      ).bind(addonId, voterHmac, nowSec),
      env.DB.prepare(
        `INSERT INTO addon_metrics (addon_id, downloads, upvotes, updated_at)
         VALUES (?, 0, (SELECT COUNT(*) FROM addon_upvotes WHERE addon_id = ?), ?)
         ON CONFLICT(addon_id) DO UPDATE SET
           upvotes = (SELECT COUNT(*) FROM addon_upvotes WHERE addon_id = ?),
           updated_at = excluded.updated_at`,
      ).bind(addonId, addonId, nowSec, addonId),
      env.DB.prepare("SELECT upvotes FROM addon_metrics WHERE addon_id = ?").bind(addonId),
    ]);

    const inserted = (results[0]?.meta.changes ?? 0) > 0;
    const countRow = results[2]?.results[0] as UpvoteCountRow | undefined;
    const upvotes = Number(countRow?.upvotes ?? 0);

    return jsonResponse(
      {
        addon_id: addonId,
        upvoted: true,
        changed: inserted,
        upvotes,
      },
      200,
      { "Cache-Control": "no-store" },
    );
  }

  // DELETE /v1/upvotes/:id
  const results = await env.DB.batch([
    env.DB.prepare(
      "DELETE FROM addon_upvotes WHERE addon_id = ? AND voter_hmac = ?",
    ).bind(addonId, voterHmac),
    env.DB.prepare(
      `UPDATE addon_metrics
       SET upvotes = (SELECT COUNT(*) FROM addon_upvotes WHERE addon_id = ?),
           updated_at = ?
       WHERE addon_id = ?`,
    ).bind(addonId, nowSec, addonId),
    env.DB.prepare("SELECT upvotes FROM addon_metrics WHERE addon_id = ?").bind(addonId),
  ]);

  const removed = (results[0]?.meta.changes ?? 0) > 0;
  const countRow = results[2]?.results[0] as UpvoteCountRow | undefined;
  const upvotes = Number(countRow?.upvotes ?? 0);

  return jsonResponse(
    {
      addon_id: addonId,
      upvoted: false,
      changed: removed,
      upvotes,
    },
    200,
    { "Cache-Control": "no-store" },
  );
}
