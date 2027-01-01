import type { Env } from "./types.ts";
import { errorResponse } from "./types.ts";
import { isValidAddonId, isValidVersion } from "./validation.ts";

const metadata = new Map([
  ["/v1/root.json", 256 * 1024],
  ["/v1/catalog.json", 8 * 1024 * 1024],
]);

// Only the reviewed release tree is addressable. No arbitrary object keys,
// percent decoding, redirects, or access to the submission staging bucket.
export async function publishedObject(
  path: string, request: Request, env: Env,
): Promise<Response | null> {
  const max = metadata.get(path);
  if (!max && !path.startsWith("/v1/packages/")) return null;
  if (!max) {
    const match = path.length <= 268 &&
      /^\/v1\/packages\/(.+)-(\d+\.\d+\.\d+)\.irori-ext\.zip$/.exec(path);
    if (!match || !isValidAddonId(match[1] ?? "") || !isValidVersion(match[2])) {
      return errorResponse(404, "not_found", "Unknown archive");
    }
  }
  if (request.method !== "GET" && request.method !== "HEAD") {
    return errorResponse(405, "method_not_allowed", "Use GET or HEAD", undefined, {
      Allow: "GET, HEAD",
    });
  }
  const store = env.PUBLIC_CATALOG;
  if (!store || Object.is(store, env.STAGING_BUCKET)) {
    return errorResponse(503, "catalog_unavailable", "Catalog unavailable");
  }
  const key = path.slice(1);
  const item = request.method === "HEAD" ? await store.head(key) : await store.get(key);
  if (!item) return errorResponse(404, "not_found", "Release not found");
  const body = "body" in item ? item.body as ReadableStream<Uint8Array> : null;
  if (item.key !== key || !Number.isSafeInteger(item.size) ||
      item.size <= 0 || item.size > (max ?? 4 * 1024 * 1024 + 128 * 1024) ||
      (request.method === "GET" && !body)) {
    await body?.cancel();
    return errorResponse(502, "invalid_object", "Invalid release object");
  }
  return new Response(body, {
    headers: {
      "Content-Length": String(item.size),
      "Content-Type": max ? "application/json; charset=utf-8" : "application/zip",
      "X-Content-Type-Options": "nosniff",
      "Cache-Control": max
        ? "public, max-age=60, must-revalidate, no-transform"
        : "public, max-age=31536000, immutable, no-transform",
    },
  });
}
