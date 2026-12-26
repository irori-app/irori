import { describe, expect, test } from "bun:test";
import { createApp } from "../src/router.ts";
import {
  createTestEnv,
  MockD1Database,
  MockExecutionContext,
  MockR2Bucket,
} from "./mocks.ts";

describe("GET /v1/metrics.json and anonymous downloads", () => {
  test("GET /v1/metrics.json returns MetricsSnapshot shape with Cache-Control: public, max-age=60", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 1, 12, 0, 0);

    await db
      .prepare(
        "INSERT INTO addon_metrics (addon_id, downloads, upvotes, updated_at) VALUES (?, ?, ?, ?)",
      )
      .bind("community.midnight-shelf", 42, 7, Math.floor(nowMs / 1000))
      .run();

    const env = createTestEnv(db, bucket);
    const app = createApp({ nowMs: () => nowMs });

    const res = await app.fetch(new Request("https://addons.irori.app/v1/metrics.json"), env, ctx);
    expect(res.status).toBe(200);
    expect(res.headers.get("Cache-Control")).toBe("public, max-age=60");
    expect(res.headers.get("Content-Type")).toContain("application/json");

    const json = (await res.json()) as {
      generated_at: number;
      packs: Record<string, { downloads: number; upvotes: number }>;
    };
    expect(json.generated_at).toBe(Math.floor(nowMs / 1000));
    expect(json.packs).toEqual({
      "community.midnight-shelf": { downloads: 42, upvotes: 7 },
    });

    db.close();
  });

  test("deduplicates IPv4 /24 and IPv6 /48 subnets, rotates salt across UTC days, batches D1 writes, and never persists raw IPs", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    let currentMs = Date.UTC(2026, 3, 1, 10, 0, 0); // 2026-04-01

    const env = createTestEnv(db, bucket, {
      DOWNLOAD_FLUSH_THRESHOLD: "3",
      DOWNLOAD_FLUSH_INTERVAL_MS: "60000",
    });
    const app = createApp({ nowMs: () => currentMs });

    const sendDownload = async (
      addonId: string,
      ip: string,
      method: "POST" | "GET" = "POST",
    ) => {
      const res = await app.fetch(
        new Request(`https://addons.irori.app/v1/downloads/${addonId}`, {
          method,
          headers: { "CF-Connecting-IP": ip },
        }),
        env,
        ctx,
      );
      return { status: res.status, body: (await res.json()) as Record<string, unknown>, headers: res.headers };
    };

    // Invalid addon_id rejected
    const invalid = await sendDownload("local.draft", "203.0.113.10");
    expect(invalid.status).toBe(400);

    // 1. First IPv4 host in 203.0.113.0/24 -> counted (buffered, 0 D1 writes yet)
    const r1 = await sendDownload("community.ember-dusk", "203.0.113.10");
    expect(r1.status).toBe(202);
    expect(r1.body["counted"]).toBe(true);
    expect(r1.headers.get("Cache-Control")).toBe("no-store");
    await ctx.flushWaitUntil();
    expect(db.batchCallCount).toBe(0);

    // Same IPv4 /24 with different host octet -> deduplicated
    const r1Dup = await sendDownload("community.ember-dusk", "203.0.113.250", "GET");
    expect(r1Dup.status).toBe(200);
    expect(r1Dup.body["counted"]).toBe(false);

    // IPv4-mapped IPv6 in the same /24 -> deduplicated
    const r1MappedDup = await sendDownload("community.ember-dusk", "::ffff:203.0.113.99");
    expect(r1MappedDup.status).toBe(202);
    expect(r1MappedDup.body["counted"]).toBe(false);

    // 2. IPv6 host in 2001:db8:abcd::/48 -> counted (buffered, still < threshold 3)
    const r2 = await sendDownload("community.ember-dusk", "2001:db8:abcd:0001::1");
    expect(r2.status).toBe(202);
    expect(r2.body["counted"]).toBe(true);
    await ctx.flushWaitUntil();
    expect(db.batchCallCount).toBe(0);

    // Same IPv6 /48 with different interface/subnet bits -> deduplicated
    const r2Dup = await sendDownload("community.ember-dusk", "2001:db8:abcd:ffff::9999");
    expect(r2Dup.status).toBe(202);
    expect(r2Dup.body["counted"]).toBe(false);

    // 3. Different IPv6 /48 -> reaches threshold 3, triggers single D1 batch flush via ctx.waitUntil
    const r3 = await sendDownload("community.ember-dusk", "2001:db8:abce::1");
    expect(r3.status).toBe(202);
    expect(r3.body["counted"]).toBe(true);
    await ctx.flushWaitUntil();
    expect(db.batchCallCount).toBe(1);

    // Verify D1 now has downloads = 3
    const metricsRes = await app.fetch(
      new Request("https://addons.irori.app/v1/metrics.json"),
      env,
      ctx,
    );
    const metrics = (await metricsRes.json()) as {
      packs: Record<string, { downloads: number; upvotes: number }>;
    };
    expect(metrics.packs["community.ember-dusk"]).toEqual({ downloads: 3, upvotes: 0 });

    // Advance clock past UTC midnight (2026-04-02) -> volatile daily salt rotates & dedup resets
    currentMs = Date.UTC(2026, 3, 2, 0, 5, 0);
    const rNextDay = await sendDownload("community.ember-dusk", "203.0.113.10");
    expect(rNextDay.status).toBe(202);
    expect(rNextDay.body["counted"]).toBe(true);
    expect(app.downloadCounter.currentDay()).toBe("2026-04-02");
    await ctx.flushWaitUntil();

    // Verify ZERO raw IPs or subnet prefixes ever appeared in any D1 SQL query or parameter
    const allD1Payload = JSON.stringify(db.executedQueries);
    for (const forbidden of [
      "203.0.113.10",
      "203.0.113.250",
      "203.0.113.99",
      "203.0.113.0/24",
      "2001:db8:abcd",
      "2001:db8:abce",
      "/24",
      "/48",
    ]) {
      expect(allD1Payload).not.toContain(forbidden);
    }

    db.close();
  });

  test("flushes pending downloads after flush interval and serves health/404/405 properly", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    let currentMs = Date.UTC(2026, 3, 5, 10, 0, 0);

    const env = createTestEnv(db, bucket, {
      DOWNLOAD_FLUSH_THRESHOLD: "50",
      DOWNLOAD_FLUSH_INTERVAL_MS: "10000",
    });
    const app = createApp({ nowMs: () => currentMs });

    const health = await app.fetch(new Request("https://addons.irori.app/v1/health"), env, ctx);
    expect(health.status).toBe(200);
    expect(await health.json()).toEqual({ status: "ok" });

    const wrongMethod = await app.fetch(
      new Request("https://addons.irori.app/v1/metrics.json", { method: "POST" }),
      env,
      ctx,
    );
    expect(wrongMethod.status).toBe(405);
    expect(wrongMethod.headers.get("Allow")).toBe("GET");

    const notFound = await app.fetch(
      new Request("https://addons.irori.app/v1/unknown"),
      env,
      ctx,
    );
    expect(notFound.status).toBe(404);

    // First download buffered below threshold
    await app.fetch(
      new Request("https://addons.irori.app/v1/downloads/community.interval-test", {
        method: "POST",
        headers: { "CF-Connecting-IP": "198.51.100.1" },
      }),
      env,
      ctx,
    );
    await ctx.flushWaitUntil();
    expect(db.batchCallCount).toBe(0);

    // Advance past flush interval -> next request triggers background D1 flush
    currentMs += 15_000;
    await app.fetch(
      new Request("https://addons.irori.app/v1/downloads/community.interval-test", {
        method: "POST",
        headers: { "CF-Connecting-IP": "198.51.101.1" },
      }),
      env,
      ctx,
    );
    await ctx.flushWaitUntil();
    expect(db.batchCallCount).toBe(1);

    const row = db.sqlite
      .query("SELECT downloads FROM addon_metrics WHERE addon_id = ?")
      .get("community.interval-test") as { downloads: number };
    expect(row.downloads).toBe(2);

    db.close();
  });
});
