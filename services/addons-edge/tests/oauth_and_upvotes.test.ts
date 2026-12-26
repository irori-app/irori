import { describe, expect, test } from "bun:test";
import { deriveIdentityHmac, signAuthJwt } from "../src/crypto.ts";
import { createApp } from "../src/router.ts";
import {
  createMockFetch,
  createTestEnv,
  MockD1Database,
  MockExecutionContext,
  MockR2Bucket,
} from "./mocks.ts";

function makeDiscordSnowflake(timestampMs: number, workerBits = 1n): string {
  const discordEpoch = 1_420_070_400_000n;
  return (((BigInt(timestampMs) - discordEpoch) << 22n) | workerBits).toString();
}

describe("OAuth age gate and idempotent HMAC upvotes", () => {
  test("GitHub OAuth rejects accounts younger than 7 days with 403 and accepts >= 7 days", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 10, 12, 0, 0);
    const nowSec = Math.floor(nowMs / 1000);

    const { fetchImpl } = createMockFetch(async (call) => {
      if (call.url === "https://github.com/login/oauth/access_token") {
        const parsed = JSON.parse(call.body ?? "{}") as { code?: string };
        return Response.json({ access_token: `gho_${parsed.code}` });
      }
      if (call.url === "https://api.github.com/user") {
        if (call.headers["authorization"] === "Bearer gho_new_user_code") {
          return Response.json({
            id: 90001,
            created_at: new Date((nowSec - 3 * 86_400) * 1000).toISOString(),
          });
        }
        return Response.json({
          id: 424242,
          created_at: new Date((nowSec - 30 * 86_400) * 1000).toISOString(),
        });
      }
      return new Response("not found", { status: 404 });
    });

    const env = createTestEnv(db, bucket);
    const app = createApp({ nowMs: () => nowMs, fetchImpl });

    // Account age 3 days -> 403
    const tooNewRes = await app.fetch(
      new Request("https://addons.irori.app/v1/auth/oauth/callback", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ provider: "github", code: "new_user_code" }),
      }),
      env,
      ctx,
    );
    expect(tooNewRes.status).toBe(403);
    const tooNewJson = (await tooNewRes.json()) as { error: string; min_account_age_days: number };
    expect(tooNewJson.error).toBe("account_too_new");
    expect(tooNewJson.min_account_age_days).toBe(7);

    // Account age 30 days -> 200 with access + refresh JWTs
    const okRes = await app.fetch(
      new Request("https://addons.irori.app/v1/auth/oauth/callback", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ provider: "github", code: "veteran_code" }),
      }),
      env,
      ctx,
    );
    expect(okRes.status).toBe(200);
    const okJson = (await okRes.json()) as {
      token_type: string;
      access_token: string;
      refresh_token: string;
      provider: string;
    };
    expect(okJson.token_type).toBe("Bearer");
    expect(okJson.provider).toBe("github");
    expect(okJson.access_token.split(".").length).toBe(3);

    // Refresh flow mints a fresh access token, while passing an access token fails with 401
    const badRefresh = await app.fetch(
      new Request("https://addons.irori.app/v1/auth/refresh", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ refresh_token: okJson.access_token }),
      }),
      env,
      ctx,
    );
    expect(badRefresh.status).toBe(401);

    const goodRefresh = await app.fetch(
      new Request("https://addons.irori.app/v1/auth/refresh", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ refresh_token: okJson.refresh_token }),
      }),
      env,
      ctx,
    );
    expect(goodRefresh.status).toBe(200);

    db.close();
  });

  test("Discord OAuth verifies snowflake account age >= 7 days", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 10, 12, 0, 0);

    const youngSnowflake = makeDiscordSnowflake(nowMs - 2 * 86_400 * 1000, 1n);
    const oldSnowflake = makeDiscordSnowflake(nowMs - 14 * 86_400 * 1000, 2n);

    const { fetchImpl } = createMockFetch(async (call) => {
      if (call.url === "https://discord.com/api/oauth2/token") {
        const form = new URLSearchParams(call.body ?? "");
        return Response.json({ access_token: `dc_${form.get("code")}` });
      }
      if (call.url === "https://discord.com/api/users/@me") {
        const id =
          call.headers["authorization"] === "Bearer dc_young" ? youngSnowflake : oldSnowflake;
        return Response.json({ id });
      }
      return new Response("not found", { status: 404 });
    });

    const env = createTestEnv(db, bucket);
    const app = createApp({ nowMs: () => nowMs, fetchImpl });

    const youngRes = await app.fetch(
      new Request("https://addons.irori.app/v1/auth/oauth/callback", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ provider: "discord", code: "young" }),
      }),
      env,
      ctx,
    );
    expect(youngRes.status).toBe(403);

    const oldRes = await app.fetch(
      new Request("https://addons.irori.app/v1/auth/oauth/callback", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ provider: "discord", code: "old" }),
      }),
      env,
      ctx,
    );
    expect(oldRes.status).toBe(200);

    db.close();
  });

  test("idempotent upvote and unvote store only HMAC(pepper, provider:id) in D1 and enforce age gate", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 10, 12, 0, 0);
    const nowSec = Math.floor(nowMs / 1000);
    const env = createTestEnv(db, bucket);
    const app = createApp({ nowMs: () => nowMs });

    const rawUserA = "github-user-991188";
    const rawUserB = "discord-user-772266";

    const jwtYoung = await signAuthJwt(
      {
        sub: "too-young-user",
        provider: "github",
        account_created_at: nowSec - 6 * 86_400, // 6 days < 7 days
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    const jwtA = await signAuthJwt(
      {
        sub: rawUserA,
        provider: "github",
        account_created_at: nowSec - 10 * 86_400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    const jwtB = await signAuthJwt(
      {
        sub: rawUserB,
        provider: "discord",
        account_created_at: nowSec - 60 * 86_400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    // Unauthenticated rejected -> 401
    const noAuth = await app.fetch(
      new Request("https://addons.irori.app/v1/upvotes/community.neon-pulse", { method: "POST" }),
      env,
      ctx,
    );
    expect(noAuth.status).toBe(401);

    // Account < 7 days rejected -> 403
    const youngVote = await app.fetch(
      new Request("https://addons.irori.app/v1/upvotes/community.neon-pulse", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwtYoung}` },
      }),
      env,
      ctx,
    );
    expect(youngVote.status).toBe(403);

    // User A first upvote -> upvotes = 1, changed = true
    const voteA1 = await app.fetch(
      new Request("https://addons.irori.app/v1/upvotes/community.neon-pulse", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwtA}` },
      }),
      env,
      ctx,
    );
    expect(voteA1.status).toBe(200);
    expect(await voteA1.json()).toEqual({
      addon_id: "community.neon-pulse",
      upvoted: true,
      changed: true,
      upvotes: 1,
    });

    // User A duplicate upvote -> idempotent, upvotes stays 1, changed = false
    const voteA2 = await app.fetch(
      new Request("https://addons.irori.app/v1/upvotes/community.neon-pulse", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwtA}` },
      }),
      env,
      ctx,
    );
    expect(voteA2.status).toBe(200);
    expect(await voteA2.json()).toEqual({
      addon_id: "community.neon-pulse",
      upvoted: true,
      changed: false,
      upvotes: 1,
    });

    // User B upvote -> upvotes = 2
    const voteB = await app.fetch(
      new Request("https://addons.irori.app/v1/upvotes/community.neon-pulse", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwtB}` },
      }),
      env,
      ctx,
    );
    expect(voteB.status).toBe(200);
    expect(await voteB.json()).toEqual({
      addon_id: "community.neon-pulse",
      upvoted: true,
      changed: true,
      upvotes: 2,
    });

    // Verify D1 stores ONLY the peppered HMAC and NEVER raw user IDs
    const expectedHmacA = await deriveIdentityHmac(env.UPVOTE_PEPPER, "github", rawUserA);
    const expectedHmacB = await deriveIdentityHmac(env.UPVOTE_PEPPER, "discord", rawUserB);
    const storedRows = db.sqlite
      .query("SELECT addon_id, voter_hmac FROM addon_upvotes ORDER BY voter_hmac ASC")
      .all() as Array<{ addon_id: string; voter_hmac: string }>;
    expect(storedRows.map((r) => r.voter_hmac).sort()).toEqual(
      [expectedHmacA, expectedHmacB].sort(),
    );

    const allD1Payload = JSON.stringify(db.executedQueries);
    expect(allD1Payload).not.toContain(rawUserA);
    expect(allD1Payload).not.toContain(rawUserB);

    // User A unvotes -> upvotes = 1, changed = true
    const delA1 = await app.fetch(
      new Request("https://addons.irori.app/v1/upvotes/community.neon-pulse", {
        method: "DELETE",
        headers: { Authorization: `Bearer ${jwtA}` },
      }),
      env,
      ctx,
    );
    expect(delA1.status).toBe(200);
    expect(await delA1.json()).toEqual({
      addon_id: "community.neon-pulse",
      upvoted: false,
      changed: true,
      upvotes: 1,
    });

    // Repeated DELETE -> idempotent, upvotes stays 1, changed = false
    const delA2 = await app.fetch(
      new Request("https://addons.irori.app/v1/upvotes/community.neon-pulse", {
        method: "DELETE",
        headers: { Authorization: `Bearer ${jwtA}` },
      }),
      env,
      ctx,
    );
    expect(delA2.status).toBe(200);
    expect(await delA2.json()).toEqual({
      addon_id: "community.neon-pulse",
      upvoted: false,
      changed: false,
      upvotes: 1,
    });

    // metrics.json reflects upvotes = 1
    const metricsRes = await app.fetch(
      new Request("https://addons.irori.app/v1/metrics.json"),
      env,
      ctx,
    );
    const metrics = (await metricsRes.json()) as {
      packs: Record<string, { downloads: number; upvotes: number }>;
    };
    expect(metrics.packs["community.neon-pulse"]).toEqual({ downloads: 0, upvotes: 1 });

    db.close();
  });
});
