import { describe, expect, test } from "bun:test";
import { createApp } from "../src/router.ts";
import { createTestEnv, MockD1Database, MockExecutionContext, MockR2Bucket } from "./mocks.ts";

const archive = "packages/irori.my-addon-1.0.2.irori-ext.zip";
function fixture(size = 3) {
  const app = createApp();
  const env = createTestEnv(new MockD1Database(), new MockR2Bucket());
  const seen: string[] = [];
  env.PUBLIC_CATALOG = {
    async head(key) {
      seen.push("head:" + key);
      return { key, size };
    },
    async get(key) {
      seen.push(key);
      if (key.includes("absent")) return null;
      return { key, size, body: new Response("abc").body! };
    },
  };
  const fetch = (path: string, method = "GET") =>
    app.fetch(new Request("https://addons.irori.app/v1/" + path, { method }),
      env, new MockExecutionContext());
  return { env, seen, fetch };
}

describe("released objects", () => {
  test("metadata revalidates, immutable ZIP streams from a separate bucket", async () => {
    const { fetch, seen } = fixture();
    for (const path of ["root.json", "catalog.json", archive]) {
      const reply = await fetch(path);
      expect(reply.status).toBe(200);
      expect(await reply.text()).toBe("abc");
      expect(reply.headers.get("Cache-Control")).toContain(path === archive ? "immutable" : "must-revalidate");
      expect(reply.headers.get("Content-Type")).toContain(path === archive ? "zip" : "json");
      expect(reply.headers.get("X-Content-Type-Options")).toBe("nosniff");
    }
    const head = await fetch(archive, "HEAD");
    expect(head.headers.get("Content-Length")).toBe("3");
    expect(head.body).toBeNull();
    expect(seen).toEqual(["v1/root.json", "v1/catalog.json", "v1/" + archive, "head:v1/" + archive]);
  });

  test("no writes or staging reads", async () => {
    const { env, fetch, seen } = fixture();
    for (const path of ["packages/", "packages/secret.pem", "packages/local.dev-1.2.3.irori-ext.zip",
                        archive + ".bak", archive.replace(".", "%2f"), "staging/abc", "bootstrap.json"]) {
      expect((await fetch(path)).status).toBe(404);
    }
    for (const method of ["POST", "PUT", "DELETE"]) {
      expect((await fetch(archive, method)).status).toBe(405);
    }
    expect(seen).toHaveLength(0);
    expect((await fetch(archive.replace("irori", "absent"))).status).toBe(404);
    delete env.PUBLIC_CATALOG;
    expect((await fetch("catalog.json")).status).toBe(503);
  });

  test("rejects empty and oversized objects before serving", async () => {
    for (const [name, max] of [["root.json", 256 * 1024], ["catalog.json", 8 * 1024 * 1024],
                                [archive, 4 * 1024 * 1024 + 128 * 1024]] as const) {
      expect((await fixture(0).fetch(name)).status).toBe(502);
      expect((await fixture(max + 1).fetch(name)).status).toBe(502);
      expect((await fixture(max + 1).fetch(name, "HEAD")).status).toBe(502);
    }
  });
});
