import { describe, expect, test } from "bun:test";
import { deriveIdentityHmac, sha256Hex, signAuthJwt } from "../src/crypto.ts";
import { createApp } from "../src/router.ts";
import {
  createMockFetch,
  createTestEnv,
  MockD1Database,
  MockExecutionContext,
  MockR2Bucket,
} from "./mocks.ts";

function makeChunkedStream(chunks: Uint8Array[]): ReadableStream<Uint8Array> {
  let index = 0;
  return new ReadableStream<Uint8Array>({
    pull(controller) {
      if (index >= chunks.length) {
        controller.close();
        return;
      }
      controller.enqueue(chunks[index]!);
      index += 1;
    },
  });
}

describe("Zero-git OAuth submission (init, streaming R2 upload, finalize)", () => {
  test("streams upload directly to R2, commits only metadata+SHA-256+R2 key to GitHub PR, allows author update, and rejects hijacks with 403", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 12, 15, 0, 0);
    const nowSec = Math.floor(nowMs / 1000);
    const env = createTestEnv(db, bucket);

    const branchExists = new Set<string>();
    const repoFiles = new Map<string, { sha: string; contentBase64: string }>();
    let nextPrNumber = 101;
    const pullRequests = new Map<number, { title: string; body: string; head: string }>();

    const { fetchImpl, calls } = createMockFetch(async (call) => {
      const url = new URL(call.url);
      const path = url.pathname;

      if (path === "/repos/irori-app/irori-addons/git/ref/heads/main" && call.method === "GET") {
        return Response.json({ object: { sha: "base-commit-sha-111" } });
      }
      if (path.startsWith("/repos/irori-app/irori-addons/git/ref/heads/") && call.method === "GET") {
        const ref = decodeURIComponent(path.slice("/repos/irori-app/irori-addons/git/ref/heads/".length));
        if (!branchExists.has(ref)) {
          return new Response("not found", { status: 404 });
        }
        return Response.json({ object: { sha: "branch-commit-sha-222" } });
      }
      if (path === "/repos/irori-app/irori-addons/git/refs" && call.method === "POST") {
        const body = JSON.parse(call.body ?? "{}") as { ref: string };
        branchExists.add(body.ref.replace(/^refs\/heads\//, ""));
        return Response.json({ ref: body.ref }, { status: 201 });
      }
      if (path.startsWith("/repos/irori-app/irori-addons/contents/") && call.method === "GET") {
        const filePath = path.slice("/repos/irori-app/irori-addons/contents/".length);
        const existing = repoFiles.get(filePath);
        if (!existing) {
          return new Response("not found", { status: 404 });
        }
        return Response.json({ sha: existing.sha });
      }
      if (path.startsWith("/repos/irori-app/irori-addons/contents/") && call.method === "PUT") {
        const filePath = path.slice("/repos/irori-app/irori-addons/contents/".length);
        const body = JSON.parse(call.body ?? "{}") as { content: string };
        const nextSha = `blob-${repoFiles.size + 1}`;
        repoFiles.set(filePath, { sha: nextSha, contentBase64: body.content });
        return Response.json({ content: { sha: nextSha } }, { status: 200 });
      }
      if (path === "/repos/irori-app/irori-addons/pulls" && call.method === "POST") {
        const body = JSON.parse(call.body ?? "{}") as { title: string; body: string; head: string };
        const num = nextPrNumber++;
        pullRequests.set(num, body);
        return Response.json(
          { number: num, html_url: `https://github.com/irori-app/irori-addons/pull/${num}` },
          { status: 201 },
        );
      }
      if (path.startsWith("/repos/irori-app/irori-addons/pulls/") && call.method === "PATCH") {
        const num = Number(path.slice("/repos/irori-app/irori-addons/pulls/".length));
        const body = JSON.parse(call.body ?? "{}") as { title: string; body: string };
        const prev = pullRequests.get(num);
        if (!prev) {
          return new Response("not found", { status: 404 });
        }
        pullRequests.set(num, { ...prev, title: body.title, body: body.body });
        return Response.json(
          { number: num, html_url: `https://github.com/irori-app/irori-addons/pull/${num}` },
          { status: 200 },
        );
      }
      return new Response(`unhandled mock route: ${call.method} ${call.url}`, { status: 500 });
    });

    const app = createApp({ nowMs: () => nowMs, fetchImpl });

    const authorRawId = "gh-author-1001";
    const attackerRawId = "gh-attacker-9999";

    const authorJwt = await signAuthJwt(
      {
        sub: authorRawId,
        provider: "github",
        account_created_at: nowSec - 90 * 86_400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    const attackerJwt = await signAuthJwt(
      {
        sub: attackerRawId,
        provider: "github",
        account_created_at: nowSec - 90 * 86_400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    // Fake ZIP bytes split across 3 chunks
    const zipChunk1 = new Uint8Array([0x50, 0x4b, 0x03, 0x04, 1, 2, 3, 4]);
    const zipChunk2 = new Uint8Array(4096).fill(0x5a);
    const zipChunk3 = new Uint8Array(1024).fill(0x33);
    const fullZip = new Uint8Array(zipChunk1.length + zipChunk2.length + zipChunk3.length);
    fullZip.set(zipChunk1, 0);
    fullZip.set(zipChunk2, zipChunk1.length);
    fullZip.set(zipChunk3, zipChunk1.length + zipChunk2.length);
    const zipSha256 = await sha256Hex(fullZip);

    const reserved = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: { Authorization: `Bearer ${authorJwt}`, "Content-Type": "application/json" },
        body: JSON.stringify({ addon_id: "irori.queue", version: "1.0.0", kind: "extension",
          name: "Queue", description: "Reserved", sha256: zipSha256, size_bytes: fullZip.byteLength }),
      }), env, ctx,
    );
    expect(reserved.status).toBe(400);

    // 1. Init submission v1.0.0
    const initRes = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          addon_id: "community.ember-dusk",
          version: "1.0.0",
          kind: "pack",
          name: "Ember Dusk",
          description: "Warm sunset palette for desktop and Big Picture",
          sha256: zipSha256,
          size_bytes: fullZip.byteLength,
        }),
      }),
      env,
      ctx,
    );
    expect(initRes.status).toBe(201);
    const initJson = (await initRes.json()) as {
      upload_token: string;
      upload_url: string;
      r2_key: string;
    };
    expect(initJson.r2_key).toMatch(/^staging\/community\.ember-dusk\/1\.0\.0\/[0-9a-f]{32}\.zip$/);

    // Attacker trying to use author's upload token is rejected with 403
    const hijackUpload = await app.fetch(
      new Request(`https://addons.irori.app${initJson.upload_url}`, {
        method: "PUT",
        headers: {
          Authorization: `Bearer ${attackerJwt}`,
          "Content-Length": String(fullZip.byteLength),
        },
        body: makeChunkedStream([zipChunk1, zipChunk2, zipChunk3]),
      }),
      env,
      ctx,
    );
    expect(hijackUpload.status).toBe(403);

    // 2. Author streams archive directly to R2 staging
    const uploadRes = await app.fetch(
      new Request(`https://addons.irori.app${initJson.upload_url}`, {
        method: "PUT",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Length": String(fullZip.byteLength),
        },
        body: makeChunkedStream([zipChunk1, zipChunk2, zipChunk3]),
      }),
      env,
      ctx,
    );
    expect(uploadRes.status).toBe(200);
    const uploadJson = (await uploadRes.json()) as {
      uploaded: boolean;
      sha256: string;
      size_bytes: number;
      r2_key: string;
    };
    expect(uploadJson).toMatchObject({
      uploaded: true,
      sha256: zipSha256,
      size_bytes: fullZip.byteLength,
      r2_key: initJson.r2_key,
    });

    // Verify R2 received a ReadableStream directly (never buffered into one array)
    const staged = bucket.objects.get(initJson.r2_key);
    expect(staged).toBeDefined();
    expect(staged!.receivedReadableStream).toBe(true);
    expect(staged!.chunkCount).toBe(3);
    expect(staged!.sha256Hex).toBe(zipSha256);

    // 3. Finalize submission -> creates PR #101 with ONLY metadata + SHA-256 + R2 key
    const finRes = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/finalize", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ upload_token: initJson.upload_token }),
      }),
      env,
      ctx,
    );
    expect(finRes.status).toBe(201);
    const finJson = (await finRes.json()) as {
      pr_number: number;
      pr_url: string;
      updated: boolean;
      r2_key: string;
      sha256: string;
    };
    expect(finJson.pr_number).toBe(101);
    expect(finJson.updated).toBe(false);

    // Verify committed git file contains ONLY JSON metadata + SHA-256 + R2 staging key (zero ZIP bytes)
    const committedFile = repoFiles.get("submissions/community.ember-dusk.json");
    expect(committedFile).toBeDefined();
    const decodedManifest = JSON.parse(atob(committedFile!.contentBase64)) as Record<string, unknown>;
    expect(decodedManifest).toMatchObject({
      schema_version: 1,
      addon_id: "community.ember-dusk",
      version: "1.0.0",
      kind: "pack",
      name: "Ember Dusk",
      sha256: zipSha256,
      size_bytes: fullZip.byteLength,
      r2_staging_key: initJson.r2_key,
    });
    expect(repoFiles.size).toBe(1);

    // Confirm no GitHub API call ever received a .zip path
    for (const c of calls) {
      expect(c.url).not.toContain(".zip");
    }

    // Confirm D1 addon_authors stores ONLY author_hmac (no raw user ID)
    const expectedAuthorHmac = await deriveIdentityHmac(env.UPVOTE_PEPPER, "github", authorRawId);
    const authorRow = db.sqlite
      .query("SELECT addon_id, author_hmac, pr_number FROM addon_authors WHERE addon_id = ?")
      .get("community.ember-dusk") as {
      addon_id: string;
      author_hmac: string;
      pr_number: number;
    };
    expect(authorRow).toEqual({
      addon_id: "community.ember-dusk",
      author_hmac: expectedAuthorHmac,
      pr_number: 101,
    });
    expect(JSON.stringify(db.executedQueries)).not.toContain(authorRawId);

    // 4. Different user attempting to hijack existing addon_id -> 403 Forbidden
    const hijackInit = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${attackerJwt}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          addon_id: "community.ember-dusk",
          version: "1.0.1",
          kind: "pack",
          name: "Hijacked",
          sha256: zipSha256,
          size_bytes: fullZip.byteLength,
        }),
      }),
      env,
      ctx,
    );
    expect(hijackInit.status).toBe(403);
    expect(((await hijackInit.json()) as { error: string }).error).toBe("addon_ownership_mismatch");

    // 5. Original author submits v1.1.0 -> allowed and updates existing PR #101 via PATCH
    const v2Bytes = new Uint8Array(512).fill(0x77);
    const v2Sha = await sha256Hex(v2Bytes);
    const initV2 = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          addon_id: "community.ember-dusk",
          version: "1.1.0",
          kind: "pack",
          name: "Ember Dusk",
          sha256: v2Sha,
          size_bytes: v2Bytes.byteLength,
        }),
      }),
      env,
      ctx,
    );
    expect(initV2.status).toBe(201);
    const initV2Json = (await initV2.json()) as { upload_token: string; upload_url: string };

    const upV2 = await app.fetch(
      new Request(`https://addons.irori.app${initV2Json.upload_url}`, {
        method: "PUT",
        headers: { Authorization: `Bearer ${authorJwt}` },
        body: makeChunkedStream([v2Bytes]),
      }),
      env,
      ctx,
    );
    expect(upV2.status).toBe(200);

    const finV2 = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/finalize", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ upload_token: initV2Json.upload_token }),
      }),
      env,
      ctx,
    );
    expect(finV2.status).toBe(200);
    const finV2Json = (await finV2.json()) as { pr_number: number; updated: boolean };
    expect(finV2Json.pr_number).toBe(101);
    expect(finV2Json.updated).toBe(true);
    expect(pullRequests.get(101)?.title).toBe("submission(community.ember-dusk): v1.1.0");

    db.close();
  });

  test("rejects > 20 MiB submissions at init, Content-Length, and mid-stream without buffering, and rejects SHA-256 mismatch", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 12, 16, 0, 0);
    const nowSec = Math.floor(nowMs / 1000);
    const env = createTestEnv(db, bucket);
    const app = createApp({ nowMs: () => nowMs });

    const authorJwt = await signAuthJwt(
      {
        sub: "gh-author-size-check",
        provider: "github",
        account_created_at: nowSec - 30 * 86_400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    const dummySha = "a".repeat(64);
    const twentyMiB = 20 * 1024 * 1024;

    const wireLimit = 4 * 1024 * 1024 + 128 * 1024;
    for (const [kind, size, status] of [
      ["extension", wireLimit, 201],
      ["extension", wireLimit + 1, 413],
      ["pack", wireLimit + 1, 201],
    ] as const) {
      const res = await app.fetch(new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: { Authorization: "Bearer " + authorJwt, "Content-Type": "application/json" },
        body: JSON.stringify({addon_id:"community.limit", version:"1.0.0", kind, name:"Limits", sha256:dummySha, size_bytes:size}),
      }), env, ctx);
      expect(res.status).toBe(status);
      if (kind === "extension" && status === 201) {
        const body = await res.json() as {upload_url:string};
        const upload = await app.fetch(new Request("https://addons.irori.app" + body.upload_url, {
          method: "PUT",
          headers: { Authorization: "Bearer " + authorJwt, "Content-Length": String(wireLimit + 1) },
          body: new Uint8Array([0]),
        }), env, ctx);
        expect(upload.status).toBe(413);
      }
    }
    // 1. Declared size > 20 MiB at /init -> 413
    const overInit = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          addon_id: "community.huge-pack",
          version: "1.0.0",
          kind: "pack",
          name: "Huge Pack",
          sha256: dummySha,
          size_bytes: twentyMiB + 1,
        }),
      }),
      env,
      ctx,
    );
    expect(overInit.status).toBe(413);

    // Get a valid token for a 1024-byte declared archive
    const validInit = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          addon_id: "community.stream-guard",
          version: "1.0.0",
          kind: "pack",
          name: "Stream Guard",
          sha256: dummySha,
          size_bytes: 1024,
        }),
      }),
      env,
      ctx,
    );
    expect(validInit.status).toBe(201);
    const { upload_url, r2_key } = (await validInit.json()) as {
      upload_url: string;
      r2_key: string;
    };

    // 2. Content-Length > 20 MiB on upload -> 413 before touching R2
    const overHeader = await app.fetch(
      new Request(`https://addons.irori.app${upload_url}`, {
        method: "PUT",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Length": String(twentyMiB + 1024),
        },
        body: makeChunkedStream([new Uint8Array(16)]),
      }),
      env,
      ctx,
    );
    expect(overHeader.status).toBe(413);
    expect(bucket.putCalls.length).toBe(0);

    // 3. Streaming > 20 MiB with NO Content-Length header -> aborted mid-stream with 413
    // Generates 64 KiB chunks lazily (never allocates 20 MiB in RAM) and stops immediately at cap.
    const chunk64k = new Uint8Array(64 * 1024);
    let chunksGenerated = 0;
    const hugeStream = new ReadableStream<Uint8Array>({
      pull(controller) {
        if (chunksGenerated >= 330) {
          controller.close();
          return;
        }
        chunksGenerated += 1;
        controller.enqueue(chunk64k);
      },
    });

    const overStream = await app.fetch(
      new Request(`https://addons.irori.app${upload_url}`, {
        method: "PUT",
        headers: { Authorization: `Bearer ${authorJwt}` },
        body: hugeStream,
      }),
      env,
      ctx,
    );
    expect(overStream.status).toBe(413);
    // 20 MiB = 320 chunks of 64 KiB; stream must abort right after chunk 321 (well before 330).
    expect(chunksGenerated).toBeLessThanOrEqual(322);
    expect(bucket.objects.has(r2_key)).toBe(false);

    // 4. Correct size (1024 bytes) but wrong SHA-256 -> 422 and R2 object cleaned up
    const badShaRes = await app.fetch(
      new Request(`https://addons.irori.app${upload_url}`, {
        method: "PUT",
        headers: {
          Authorization: `Bearer ${authorJwt}`,
          "Content-Length": "1024",
        },
        body: makeChunkedStream([new Uint8Array(1024).fill(0x42)]),
      }),
      env,
      ctx,
    );
    expect(badShaRes.status).toBe(422);
    expect(((await badShaRes.json()) as { error: string }).error).toBe("sha256_mismatch");
    expect(bucket.objects.has(r2_key)).toBe(false);

    db.close();
  });

  test("concurrent first-time finalizations for the same addon_id allow only one owner and one PR", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 12, 15, 0, 0);
    const nowSec = Math.floor(nowMs / 1000);
    const env = createTestEnv(db, bucket);

    let prCount = 0;
    const { fetchImpl } = createMockFetch(async (call) => {
      const url = new URL(call.url);
      const path = url.pathname;
      if (path === "/repos/irori-app/irori-addons/git/ref/heads/main" && call.method === "GET") {
        return Response.json({ object: { sha: "base-sha-1" } });
      }
      if (path.startsWith("/repos/irori-app/irori-addons/git/ref/heads/") && call.method === "GET") {
        return new Response("not found", { status: 404 });
      }
      if (path === "/repos/irori-app/irori-addons/git/refs" && call.method === "POST") {
        return Response.json({ ref: "refs/heads/submission/org.example.race" }, { status: 201 });
      }
      if (path.includes("/contents/submissions/") && call.method === "GET") {
        return new Response("not found", { status: 404 });
      }
      if (path.includes("/contents/submissions/") && call.method === "PUT") {
        return Response.json({ commit: { sha: "commit-sha" } }, { status: 201 });
      }
      if (path.endsWith("/pulls") && call.method === "POST") {
        prCount += 1;
        return Response.json(
          { number: 100 + prCount, html_url: `https://github.com/irori-app/irori-addons/pull/${100 + prCount}` },
          { status: 201 },
        );
      }
      return new Response("unexpected", { status: 500 });
    });

    const app = createApp({ fetchImpl, nowMs: () => nowMs });
    const userAJwt = await signAuthJwt(
      {
        provider: "github",
        sub: "owner-a",
        account_created_at: nowSec - 90 * 86400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );
    const userBJwt = await signAuthJwt(
      {
        provider: "github",
        sub: "owner-b",
        account_created_at: nowSec - 90 * 86400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    const bytesA = new TextEncoder().encode("archive-a-payload");
    const bytesB = new TextEncoder().encode("archive-b-payload");
    const shaA = await sha256Hex(bytesA);
    const shaB = await sha256Hex(bytesB);

    const initA = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: { Authorization: `Bearer ${userAJwt}`, "Content-Type": "application/json" },
        body: JSON.stringify({
          addon_id: "org.example.race",
          version: "1.0.0",
          kind: "pack",
          name: "Race Pack",
          description: "Race test A",
          sha256: shaA,
          size_bytes: bytesA.byteLength,
        }),
      }),
      env,
      ctx,
    );
    expect(initA.status).toBe(201);
    const dataA = (await initA.json()) as { upload_token: string; upload_url: string };

    const initB = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: { Authorization: `Bearer ${userBJwt}`, "Content-Type": "application/json" },
        body: JSON.stringify({
          addon_id: "org.example.race",
          version: "1.0.0",
          kind: "pack",
          name: "Race Pack",
          description: "Race test B",
          sha256: shaB,
          size_bytes: bytesB.byteLength,
        }),
      }),
      env,
      ctx,
    );
    expect(initB.status).toBe(201);
    const dataB = (await initB.json()) as { upload_token: string; upload_url: string };

    const upA = await app.fetch(
      new Request(`https://addons.irori.app${dataA.upload_url}`, {
        method: "PUT",
        headers: { Authorization: `Bearer ${userAJwt}`, "Content-Length": String(bytesA.byteLength) },
        body: makeChunkedStream([bytesA]),
      }),
      env,
      ctx,
    );
    expect(upA.status).toBe(200);

    const upB = await app.fetch(
      new Request(`https://addons.irori.app${dataB.upload_url}`, {
        method: "PUT",
        headers: { Authorization: `Bearer ${userBJwt}`, "Content-Length": String(bytesB.byteLength) },
        body: makeChunkedStream([bytesB]),
      }),
      env,
      ctx,
    );
    expect(upB.status).toBe(200);

    const [finA, finB] = await Promise.all([
      app.fetch(
        new Request("https://addons.irori.app/v1/submissions/finalize", {
          method: "POST",
          headers: { Authorization: `Bearer ${userAJwt}`, "Content-Type": "application/json" },
          body: JSON.stringify({ upload_token: dataA.upload_token }),
        }),
        env,
        ctx,
      ),
      app.fetch(
        new Request("https://addons.irori.app/v1/submissions/finalize", {
          method: "POST",
          headers: { Authorization: `Bearer ${userBJwt}`, "Content-Type": "application/json" },
          body: JSON.stringify({ upload_token: dataB.upload_token }),
        }),
        env,
        ctx,
      ),
    ]);

    const statuses = [finA.status, finB.status].sort((a, b) => a - b);
    expect(statuses).toEqual([201, 403]);
    expect(prCount).toBe(1);

    db.close();
  });

  test("wraps both Content-Length and chunked R2 uploads in FixedLengthStream when available", async () => {
    const db = new MockD1Database();
    const bucket = new MockR2Bucket();
    const ctx = new MockExecutionContext();
    const nowMs = Date.UTC(2026, 3, 12, 15, 0, 0);
    const nowSec = Math.floor(nowMs / 1000);
    const env = createTestEnv(db, bucket);
    const { fetchImpl } = createMockFetch(async () => new Response("unexpected", { status: 500 }));
    const app = createApp({ fetchImpl, nowMs: () => nowMs });

    const jwt = await signAuthJwt(
      {
        provider: "github",
        sub: "fixed-len-user",
        account_created_at: nowSec - 90 * 86400,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + 3600,
      },
      env.JWT_SIGNING_KEY,
    );

    const payload = new TextEncoder().encode("fixed-length-stream-payload");
    const sha = await sha256Hex(payload);
    const initRes = await app.fetch(
      new Request("https://addons.irori.app/v1/submissions/init", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/json" },
        body: JSON.stringify({
          addon_id: "org.example.fixedlen",
          version: "1.0.0",
          kind: "pack",
          name: "FixedLen Pack",
          description: "Tests FixedLengthStream wrapping",
          sha256: sha,
          size_bytes: payload.byteLength,
        }),
      }),
      env,
      ctx,
    );
    expect(initRes.status).toBe(201);
    const { upload_url } = (await initRes.json()) as { upload_url: string };

    const seenLengths: number[] = [];
    const globalHolder = globalThis as unknown as { FixedLengthStream?: unknown };
    const prevFixedLen = globalHolder.FixedLengthStream;
    class StubFixedLengthStream extends TransformStream<Uint8Array, Uint8Array> {
      constructor(expectedLength: number) {
        seenLengths.push(expectedLength);
        let total = 0;
        super({
          transform(chunk, controller) {
            total += chunk.byteLength;
            if (total > expectedLength) {
              controller.error(new TypeError("FixedLengthStream overflow"));
              return;
            }
            controller.enqueue(chunk);
          },
          flush(controller) {
            if (total !== expectedLength) {
              controller.error(new TypeError("FixedLengthStream short write"));
            }
          },
        });
      }
    }
    globalHolder.FixedLengthStream = StubFixedLengthStream;

    try {
      // 1. Normal upload WITH Content-Length header must still wrap in FixedLengthStream.
      const withHeader = await app.fetch(
        new Request(`https://addons.irori.app${upload_url}`, {
          method: "PUT",
          headers: {
            Authorization: `Bearer ${jwt}`,
            "Content-Length": String(payload.byteLength),
          },
          body: makeChunkedStream([payload]),
        }),
        env,
        ctx,
      );
      expect(withHeader.status).toBe(200);

      // 2. Chunked upload WITHOUT Content-Length header must also wrap in FixedLengthStream.
      const withoutHeader = await app.fetch(
        new Request(`https://addons.irori.app${upload_url}`, {
          method: "PUT",
          headers: { Authorization: `Bearer ${jwt}` },
          body: makeChunkedStream([payload]),
        }),
        env,
        ctx,
      );
      expect(withoutHeader.status).toBe(200);

      // 3. Mismatched stream length rejected cleanly with 422 size_mismatch.
      const shortBody = await app.fetch(
        new Request(`https://addons.irori.app${upload_url}`, {
          method: "PUT",
          headers: { Authorization: `Bearer ${jwt}` },
          body: makeChunkedStream([payload.slice(0, 5)]),
        }),
        env,
        ctx,
      );
      expect(shortBody.status).toBe(422);
      expect(((await shortBody.json()) as { error: string }).error).toBe("size_mismatch");

      expect(seenLengths).toEqual([payload.byteLength, payload.byteLength, payload.byteLength]);
    } finally {
      if (prevFixedLen === undefined) {
        delete globalHolder.FixedLengthStream;
      } else {
        globalHolder.FixedLengthStream = prevFixedLen;
      }
      db.close();
    }
  });
});
