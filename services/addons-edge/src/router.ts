import { publishedObject } from "./catalog.ts";
import { handleOAuthCallback, handleTokenRefresh } from "./auth.ts";
import { DownloadCounter, handleDownloadCount } from "./downloads.ts";
import { handleGetMetrics } from "./metrics.ts";
import {
  handleSubmissionFinalize,
  handleSubmissionInit,
  handleSubmissionUpload,
} from "./submissions.ts";
import type { AppOptions, Env, ExecutionContextLike } from "./types.ts";
import { errorResponse, jsonResponse } from "./types.ts";
import { handleUpvoteMutation } from "./upvotes.ts";

export interface EdgeApp {
  fetch(request: Request, env: Env, ctx: ExecutionContextLike): Promise<Response>;
  readonly downloadCounter: DownloadCounter;
}

function decodeSegment(raw: string): string | null {
  try {
    return decodeURIComponent(raw);
  } catch {
    return null;
  }
}

export function createApp(options: AppOptions = {}): EdgeApp {
  const nowMs = options.nowMs ?? (() => Date.now());
  const fetchImpl = options.fetchImpl ?? ((input, init) => fetch(input, init));
  const downloadCounter = new DownloadCounter();

  async function route(
    request: Request,
    env: Env,
    ctx: ExecutionContextLike,
  ): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;
    const method = request.method.toUpperCase();
    const currentMs = nowMs();
    const currentSec = Math.floor(currentMs / 1000);

    const published = await publishedObject(path, request, env);
    if (published) return published;

    if (path === "/v1/health") {
      if (method !== "GET") {
        return errorResponse(405, "method_not_allowed", "Use GET", undefined, { Allow: "GET" });
      }
      return jsonResponse({ status: "ok" }, 200, { "Cache-Control": "no-store" });
    }

    if (path === "/v1/metrics.json") {
      if (method !== "GET") {
        return errorResponse(405, "method_not_allowed", "Use GET", undefined, { Allow: "GET" });
      }
      return handleGetMetrics(env, downloadCounter, currentMs);
    }

    if (path === "/v1/auth/oauth/callback") {
      if (method !== "POST") {
        return errorResponse(405, "method_not_allowed", "Use POST", undefined, { Allow: "POST" });
      }
      return handleOAuthCallback(request, env, currentSec, fetchImpl);
    }

    if (path === "/v1/auth/refresh") {
      if (method !== "POST") {
        return errorResponse(405, "method_not_allowed", "Use POST", undefined, { Allow: "POST" });
      }
      return handleTokenRefresh(request, env, currentSec);
    }

    if (path.startsWith("/v1/downloads/")) {
      const rest = path.slice("/v1/downloads/".length);
      if (rest.includes("/") || rest.length === 0) {
        return errorResponse(404, "not_found", "Route not found");
      }
      if (method !== "POST" && method !== "GET") {
        return errorResponse(405, "method_not_allowed", "Use POST or GET", undefined, {
          Allow: "GET, POST",
        });
      }
      const addonId = decodeSegment(rest);
      if (!addonId) {
        return errorResponse(400, "invalid_addon_id", "Malformed percent-encoding in addon_id");
      }
      return handleDownloadCount(request, env, ctx, addonId, downloadCounter, currentMs);
    }

    if (path.startsWith("/v1/upvotes/")) {
      const rest = path.slice("/v1/upvotes/".length);
      if (rest.includes("/") || rest.length === 0) {
        return errorResponse(404, "not_found", "Route not found");
      }
      if (method !== "POST" && method !== "DELETE") {
        return errorResponse(405, "method_not_allowed", "Use POST or DELETE", undefined, {
          Allow: "POST, DELETE",
        });
      }
      const addonId = decodeSegment(rest);
      if (!addonId) {
        return errorResponse(400, "invalid_addon_id", "Malformed percent-encoding in addon_id");
      }
      return handleUpvoteMutation(request, env, addonId, currentSec);
    }

    if (path === "/v1/submissions/init") {
      if (method !== "POST") {
        return errorResponse(405, "method_not_allowed", "Use POST", undefined, { Allow: "POST" });
      }
      return handleSubmissionInit(request, env, currentSec);
    }

    if (path.startsWith("/v1/submissions/upload/")) {
      const rest = path.slice("/v1/submissions/upload/".length);
      if (rest.includes("/") || rest.length === 0) {
        return errorResponse(404, "not_found", "Route not found");
      }
      if (method !== "PUT") {
        return errorResponse(405, "method_not_allowed", "Use PUT", undefined, { Allow: "PUT" });
      }
      const token = decodeSegment(rest);
      if (!token) {
        return errorResponse(400, "invalid_upload_token", "Malformed upload token");
      }
      return handleSubmissionUpload(request, env, token, currentSec);
    }

    if (path === "/v1/submissions/finalize") {
      if (method !== "POST") {
        return errorResponse(405, "method_not_allowed", "Use POST", undefined, { Allow: "POST" });
      }
      return handleSubmissionFinalize(request, env, currentSec, fetchImpl);
    }

    return errorResponse(404, "not_found", "Route not found");
  }

  return {
    downloadCounter,
    async fetch(request: Request, env: Env, ctx: ExecutionContextLike): Promise<Response> {
      try {
        return await route(request, env, ctx);
      } catch (err) {
        console.error(
          JSON.stringify({
            message: "unhandled worker error",
            method: request.method,
            path: new URL(request.url).pathname,
            error: err instanceof Error ? err.message : String(err),
          }),
        );
        return errorResponse(500, "internal_error", "Internal server error");
      }
    },
  };
}
