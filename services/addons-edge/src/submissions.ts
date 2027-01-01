import { authenticateRequest } from "./auth.ts";
import {
  constantTimeEqual,
  deriveIdentityHmac,
  hexEncode,
  randomHex,
  signUploadToken,
  verifyUploadToken,
} from "./crypto.ts";
import { StreamingSha256 } from "./sha256.ts";
import type { Env, FetchLike } from "./types.ts";
import { errorResponse, jsonResponse } from "./types.ts";
import {
  BodyTooLargeError,
  DEFAULT_MAX_SUBMISSION_BYTES,
  InvalidJsonError,
  isValidAddonId,
  isValidAddonKind,
  isValidSha256Hex,
  isValidVersion,
  parseBoundedJson,
  parsePositiveInt,
} from "./validation.ts";

const DEFAULT_UPLOAD_TOKEN_TTL_SECONDS = 900;
const DEFAULT_GITHUB_REPO = "irori-app/irori-addons";
const DEFAULT_GITHUB_BASE_BRANCH = "main";
const MAX_NAME_LENGTH = 128;
const MAX_DESCRIPTION_LENGTH = 1024;

interface AuthorRow {
  addon_id: string;
  author_hmac: string;
  pr_number: number | null;
}

class PayloadTooLargeError extends Error {
  readonly maxBytes: number;
  constructor(maxBytes: number) {
    super(`Upload exceeds maximum allowed size of ${maxBytes} bytes`);
    this.name = "PayloadTooLargeError";
    this.maxBytes = maxBytes;
  }
}

// Match the desktop extension download cap, including ZIP headers.
function maxSubmissionBytes(env: Env, kind: string): number {
  const configured = parsePositiveInt(env.MAX_SUBMISSION_BYTES, DEFAULT_MAX_SUBMISSION_BYTES);
  return kind === "extension" ? Math.min(configured, 4 * 1024 * 1024 + 128 * 1024) : configured;
}

function encodeUtf8Base64(input: string): string {
  const bytes = new TextEncoder().encode(input);
  let binary = "";
  for (let i = 0; i < bytes.length; i++) {
    binary += String.fromCharCode(bytes[i]!);
  }
  return btoa(binary);
}

/**
 * `POST /v1/submissions/init`
 *
 * Verifies OAuth JWT + `addon_authors` ownership (blocking hijacks with `403`),
 * enforces the 20 MiB declared size cap (`413`), and mints a short-lived upload
 * capability token targeting an R2 staging key.
 */
export async function handleSubmissionInit(
  request: Request,
  env: Env,
  nowSec: number,
): Promise<Response> {
  const auth = await authenticateRequest(request, env, nowSec);
  if (!auth.ok) {
    return auth.response;
  }

  let body: Record<string, unknown>;
  try {
    body = await parseBoundedJson(request);
  } catch (err) {
    if (err instanceof BodyTooLargeError) {
      return errorResponse(413, "payload_too_large", err.message);
    }
    if (err instanceof InvalidJsonError) {
      return errorResponse(400, "invalid_json", err.message);
    }
    throw err;
  }

  const addonId = body["addon_id"];
  const version = body["version"];
  const kind = body["kind"];
  const name = body["name"];
  const description = body["description"] ?? "";
  const sha256 = body["sha256"];
  const sizeBytes = body["size_bytes"];

  if (typeof addonId !== "string" || !isValidAddonId(addonId) || addonId.startsWith("irori.")) {
    return errorResponse(400, "invalid_addon_id", "addon_id must use reverse-DNS format");
  }
  if (!isValidVersion(version)) {
    return errorResponse(400, "invalid_version", "version must be a valid semver string");
  }
  if (!isValidAddonKind(kind)) {
    return errorResponse(400, "invalid_kind", "kind must be pack or extension");
  }
  if (typeof name !== "string" || name.trim().length === 0 || name.length > MAX_NAME_LENGTH) {
    return errorResponse(400, "invalid_name", "name must be 1..128 characters");
  }
  if (typeof description !== "string" || description.length > MAX_DESCRIPTION_LENGTH) {
    return errorResponse(
      400,
      "invalid_description",
      `description must be <= ${MAX_DESCRIPTION_LENGTH} characters`,
    );
  }
  if (!isValidSha256Hex(sha256)) {
    return errorResponse(400, "invalid_sha256", "sha256 must be 64 lowercase hex characters");
  }
  if (typeof sizeBytes !== "number" || !Number.isInteger(sizeBytes) || sizeBytes <= 0) {
    return errorResponse(400, "invalid_size_bytes", "size_bytes must be a positive integer");
  }

  const maxBytes = maxSubmissionBytes(env, kind);
  if (sizeBytes > maxBytes) {
    return errorResponse(
      413,
      "payload_too_large",
      `Archive size ${sizeBytes} exceeds ${maxBytes} byte limit`,
      { max_bytes: maxBytes },
    );
  }

  const authorHmac = await deriveIdentityHmac(
    env.UPVOTE_PEPPER,
    auth.user.provider,
    auth.user.sub,
  );

  const existing = await env.DB.prepare(
    "SELECT addon_id, author_hmac, pr_number FROM addon_authors WHERE addon_id = ?",
  )
    .bind(addonId)
    .first<AuthorRow>();

  if (existing) {
    const ownsAddon = await constantTimeEqual(existing.author_hmac, authorHmac);
    if (!ownsAddon) {
      return errorResponse(
        403,
        "addon_ownership_mismatch",
        "Only the original author can submit updates for this addon_id",
      );
    }
  }

  const ttl = parsePositiveInt(env.UPLOAD_TOKEN_TTL_SECONDS, DEFAULT_UPLOAD_TOKEN_TTL_SECONDS);
  const nonce = randomHex(16);
  const r2Key = `staging/${addonId}/${version}/${nonce}.zip`;
  const exp = nowSec + ttl;

  const uploadToken = await signUploadToken(
    {
      addon_id: addonId,
      version,
      kind,
      name: name.trim(),
      description: description.trim(),
      expected_sha256: sha256,
      declared_size_bytes: sizeBytes,
      author_hmac: authorHmac,
      r2_key: r2Key,
      existing_pr_number: existing?.pr_number ?? null,
      iat: nowSec,
      exp,
      nonce,
    },
    env.UPLOAD_TOKEN_SECRET,
  );

  return jsonResponse(
    {
      addon_id: addonId,
      version,
      upload_token: uploadToken,
      upload_url: `/v1/submissions/upload/${uploadToken}`,
      r2_key: r2Key,
      max_bytes: maxBytes,
      expires_at: exp,
    },
    201,
    { "Cache-Control": "no-store" },
  );
}

/**
 * `PUT /v1/submissions/upload/:token`
 *
 * Streams the request body directly into R2 staging via a `TransformStream`
 * enforcing the per-kind byte ceiling and computing incremental O(1)-memory
 * SHA-256 without ever buffering the archive in Worker RAM.
 */
export async function handleSubmissionUpload(
  request: Request,
  env: Env,
  rawToken: string,
  nowSec: number,
): Promise<Response> {
  const auth = await authenticateRequest(request, env, nowSec);
  if (!auth.ok) {
    return auth.response;
  }

  const token = await verifyUploadToken(rawToken, env.UPLOAD_TOKEN_SECRET, nowSec);
  if (!token || token.addon_id.startsWith("irori.")) {
    return errorResponse(401, "invalid_upload_token", "Upload token is invalid or expired");
  }

  const authorHmac = await deriveIdentityHmac(
    env.UPVOTE_PEPPER,
    auth.user.provider,
    auth.user.sub,
  );
  if (!(await constantTimeEqual(authorHmac, token.author_hmac))) {
    return errorResponse(403, "upload_token_owner_mismatch", "Upload token belongs to another user");
  }

  const maxBytes = maxSubmissionBytes(env, token.kind);
  const contentLengthHeader = request.headers.get("Content-Length");
  if (contentLengthHeader !== null) {
    if (!/^[0-9]+$/.test(contentLengthHeader.trim())) {
      return errorResponse(400, "invalid_content_length", "Content-Length must be a valid integer");
    }
    const contentLength = Number.parseInt(contentLengthHeader.trim(), 10);
    if (contentLength > maxBytes) {
      return errorResponse(
        413,
        "payload_too_large",
        `Upload Content-Length ${contentLength} exceeds ${maxBytes} byte limit`,
        { max_bytes: maxBytes },
      );
    }
    if (contentLength <= 0) {
      return errorResponse(400, "empty_upload", "Upload body must not be empty");
    }
    if (contentLength !== token.declared_size_bytes) {
      return errorResponse(
        422,
        "size_mismatch",
        `Content-Length (${contentLength}) does not match declared size_bytes (${token.declared_size_bytes})`,
      );
    }
  }

  if (!request.body) {
    return errorResponse(400, "empty_upload", "Upload body stream is missing");
  }

  const hasher = new StreamingSha256();
  let bytesSeen = 0;
  let exceededLimit = false;

  const byteAndHashStream = new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, controller) {
      bytesSeen += chunk.byteLength;
      if (bytesSeen > maxBytes) {
        exceededLimit = true;
        controller.error(new PayloadTooLargeError(maxBytes));
        return;
      }
      hasher.update(chunk);
      controller.enqueue(chunk);
    },
  });

  // Pipe request.body straight through the O(1)-memory limiter into R2 staging.
  // In Cloudflare Workers, R2 `put()` requires a known-length stream; wrap with
  // `FixedLengthStream` when available so chunked uploads without Content-Length
  // do not throw inside R2.
  const limitedBody = request.body.pipeThrough(byteAndHashStream);
  const FixedLenCtor = (
    globalThis as unknown as {
      FixedLengthStream?: new (length: number) => TransformStream<Uint8Array, Uint8Array>;
    }
  ).FixedLengthStream;
  const uploadBody =
    typeof FixedLenCtor === "function"
      ? limitedBody.pipeThrough(new FixedLenCtor(token.declared_size_bytes))
      : limitedBody;

  try {
    await env.STAGING_BUCKET.put(token.r2_key, uploadBody, {
      httpMetadata: { contentType: "application/zip" },
      sha256: token.expected_sha256,
      customMetadata: {
        addon_id: token.addon_id,
        version: token.version,
        kind: token.kind,
        expected_sha256: token.expected_sha256,
        author_hmac: token.author_hmac,
      },
    });
  } catch (err) {
    await safeDeleteStagingObject(env, token.r2_key);
    if (exceededLimit || err instanceof PayloadTooLargeError) {
      return errorResponse(
        413,
        "payload_too_large",
        `Upload stream exceeded ${maxBytes} byte limit`,
        { max_bytes: maxBytes },
      );
    }
    if (bytesSeen !== token.declared_size_bytes) {
      return errorResponse(
        422,
        "size_mismatch",
        `Uploaded ${bytesSeen} bytes, expected ${token.declared_size_bytes}`,
        { expected_size_bytes: token.declared_size_bytes, actual_size_bytes: bytesSeen },
      );
    }
    throw err;
  }

  if (bytesSeen === 0) {
    await safeDeleteStagingObject(env, token.r2_key);
    return errorResponse(400, "empty_upload", "Upload stream contained zero bytes");
  }

  if (bytesSeen !== token.declared_size_bytes) {
    await safeDeleteStagingObject(env, token.r2_key);
    return errorResponse(
      422,
      "size_mismatch",
      `Uploaded ${bytesSeen} bytes, expected ${token.declared_size_bytes}`,
      { expected_size_bytes: token.declared_size_bytes, actual_size_bytes: bytesSeen },
    );
  }

  const actualSha256 = hasher.digestHex();
  if (actualSha256 !== token.expected_sha256) {
    await safeDeleteStagingObject(env, token.r2_key);
    return errorResponse(
      422,
      "sha256_mismatch",
      "Uploaded archive SHA-256 does not match declared checksum",
      { expected_sha256: token.expected_sha256, actual_sha256: actualSha256 },
    );
  }

  return jsonResponse(
    {
      addon_id: token.addon_id,
      version: token.version,
      r2_key: token.r2_key,
      sha256: actualSha256,
      size_bytes: bytesSeen,
      uploaded: true,
    },
    200,
    { "Cache-Control": "no-store" },
  );
}

async function safeDeleteStagingObject(env: Env, key: string): Promise<void> {
  try {
    await env.STAGING_BUCKET.delete(key);
  } catch (err) {
    console.error(
      JSON.stringify({
        message: "failed to clean up staging object",
        key,
        error: err instanceof Error ? err.message : String(err),
      }),
    );
  }
}

interface GitHubPrResult {
  prNumber: number;
  prUrl: string;
  updated: boolean;
}

interface SubmissionManifest {
  schema_version: 1;
  addon_id: string;
  version: string;
  kind: string;
  name: string;
  description: string;
  sha256: string;
  size_bytes: number;
  r2_staging_key: string;
  submitted_at: number;
}

async function githubRequest(
  fetchImpl: FetchLike,
  token: string,
  path: string,
  init: RequestInit,
): Promise<Response> {
  const headers = new Headers(init.headers);
  headers.set("Authorization", `Bearer ${token}`);
  headers.set("Accept", "application/vnd.github+json");
  headers.set("X-GitHub-Api-Version", "2022-11-28");
  headers.set("User-Agent", "irori-addons-edge");
  if (init.body !== undefined && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  return fetchImpl(`https://api.github.com${path}`, { ...init, headers });
}

async function upsertGitHubSubmissionPr(
  env: Env,
  fetchImpl: FetchLike,
  manifest: SubmissionManifest,
  existingPrNumber: number | null,
): Promise<GitHubPrResult | Response> {
  if (!env.GITHUB_APP_TOKEN) {
    return errorResponse(503, "github_submission_unconfigured", "GITHUB_APP_TOKEN is not configured");
  }

  const repo = env.GITHUB_REPO ?? DEFAULT_GITHUB_REPO;
  const baseBranch = env.GITHUB_BASE_BRANCH ?? DEFAULT_GITHUB_BASE_BRANCH;
  const branchName = `submission/${manifest.addon_id}`;
  const metadataPath = `submissions/${manifest.addon_id}.json`;

  // 1. Ensure the submission branch exists from baseBranch.
  const branchRefRes = await githubRequest(
    fetchImpl,
    env.GITHUB_APP_TOKEN,
    `/repos/${repo}/git/ref/heads/${encodeURIComponent(branchName)}`,
    { method: "GET" },
  );

  if (branchRefRes.status === 404) {
    const baseRefRes = await githubRequest(
      fetchImpl,
      env.GITHUB_APP_TOKEN,
      `/repos/${repo}/git/ref/heads/${encodeURIComponent(baseBranch)}`,
      { method: "GET" },
    );
    if (!baseRefRes.ok) {
      return errorResponse(502, "github_base_ref_failed", "Failed to read base branch ref");
    }
    const baseRefJson = (await baseRefRes.json()) as { object?: { sha?: string } };
    const baseSha = baseRefJson.object?.sha;
    if (!baseSha) {
      return errorResponse(502, "github_base_ref_invalid", "Base branch ref missing commit sha");
    }

    const createRefRes = await githubRequest(
      fetchImpl,
      env.GITHUB_APP_TOKEN,
      `/repos/${repo}/git/refs`,
      {
        method: "POST",
        body: JSON.stringify({
          ref: `refs/heads/${branchName}`,
          sha: baseSha,
        }),
      },
    );
    if (!createRefRes.ok) {
      return errorResponse(502, "github_create_branch_failed", "Failed to create submission branch");
    }
  } else if (!branchRefRes.ok) {
    return errorResponse(502, "github_branch_lookup_failed", "Failed to inspect submission branch");
  }

  // 2. Commit ONLY the metadata + SHA-256 + R2 staging key JSON file (never the ZIP binary).
  let existingFileSha: string | undefined;
  const existingFileRes = await githubRequest(
    fetchImpl,
    env.GITHUB_APP_TOKEN,
    `/repos/${repo}/contents/${metadataPath}?ref=${encodeURIComponent(branchName)}`,
    { method: "GET" },
  );
  if (existingFileRes.ok) {
    const existingFileJson = (await existingFileRes.json()) as { sha?: string };
    existingFileSha = existingFileJson.sha;
  } else if (existingFileRes.status !== 404) {
    return errorResponse(502, "github_contents_lookup_failed", "Failed to check existing metadata file");
  }

  const contentPayload: Record<string, unknown> = {
    message: `submission(${manifest.addon_id}): v${manifest.version}`,
    content: encodeUtf8Base64(`${JSON.stringify(manifest, null, 2)}\n`),
    branch: branchName,
  };
  if (existingFileSha) {
    contentPayload["sha"] = existingFileSha;
  }

  const putFileRes = await githubRequest(
    fetchImpl,
    env.GITHUB_APP_TOKEN,
    `/repos/${repo}/contents/${metadataPath}`,
    {
      method: "PUT",
      body: JSON.stringify(contentPayload),
    },
  );
  if (!putFileRes.ok) {
    return errorResponse(502, "github_commit_failed", "Failed to commit submission metadata");
  }

  // 3. Create or update the pull request.
  const prTitle = `submission(${manifest.addon_id}): v${manifest.version}`;
  const prBody = [
    "Automated zero-git addon submission from addons.irori.app.",
    "",
    `- Addon ID: \`${manifest.addon_id}\``,
    `- Version: \`${manifest.version}\``,
    `- Kind: \`${manifest.kind}\``,
    `- Name: ${manifest.name}`,
    `- SHA-256: \`${manifest.sha256}\``,
    `- Archive size: ${manifest.size_bytes} bytes`,
    `- R2 staging key: \`${manifest.r2_staging_key}\``,
    "",
    "Archive binary is stored in R2 staging (not committed to git) for CI verification.",
  ].join("\n");

  if (existingPrNumber !== null) {
    const patchRes = await githubRequest(
      fetchImpl,
      env.GITHUB_APP_TOKEN,
      `/repos/${repo}/pulls/${existingPrNumber}`,
      {
        method: "PATCH",
        body: JSON.stringify({
          title: prTitle,
          body: prBody,
        }),
      },
    );
    if (patchRes.ok) {
      const prJson = (await patchRes.json()) as { number?: number; html_url?: string };
      return {
        prNumber: prJson.number ?? existingPrNumber,
        prUrl: prJson.html_url ?? `https://github.com/${repo}/pull/${existingPrNumber}`,
        updated: true,
      };
    }
    if (patchRes.status !== 404 && patchRes.status !== 422) {
      return errorResponse(502, "github_pr_update_failed", "Failed to update existing pull request");
    }
  }

  const createPrRes = await githubRequest(
    fetchImpl,
    env.GITHUB_APP_TOKEN,
    `/repos/${repo}/pulls`,
    {
      method: "POST",
      body: JSON.stringify({
        title: prTitle,
        body: prBody,
        head: branchName,
        base: baseBranch,
      }),
    },
  );
  if (!createPrRes.ok) {
    return errorResponse(502, "github_pr_create_failed", "Failed to create submission pull request");
  }

  const prJson = (await createPrRes.json()) as { number?: number; html_url?: string };
  if (typeof prJson.number !== "number") {
    return errorResponse(502, "github_pr_invalid", "GitHub PR response missing number");
  }

  return {
    prNumber: prJson.number,
    prUrl: prJson.html_url ?? `https://github.com/${repo}/pull/${prJson.number}`,
    updated: false,
  };
}

/**
 * `POST /v1/submissions/finalize`
 *
 * Re-verifies author ownership in D1 and staged object integrity in R2, then
 * creates or updates a pull request in `irori-app/irori-addons` carrying only
 * metadata, `SHA-256`, and the R2 staging key.
 */
export async function handleSubmissionFinalize(
  request: Request,
  env: Env,
  nowSec: number,
  fetchImpl: FetchLike,
): Promise<Response> {
  const auth = await authenticateRequest(request, env, nowSec);
  if (!auth.ok) {
    return auth.response;
  }

  let body: Record<string, unknown>;
  try {
    body = await parseBoundedJson(request);
  } catch (err) {
    if (err instanceof BodyTooLargeError) {
      return errorResponse(413, "payload_too_large", err.message);
    }
    if (err instanceof InvalidJsonError) {
      return errorResponse(400, "invalid_json", err.message);
    }
    throw err;
  }

  const rawToken = body["upload_token"];
  if (typeof rawToken !== "string" || rawToken.length === 0) {
    return errorResponse(400, "missing_upload_token", "upload_token is required");
  }

  const token = await verifyUploadToken(rawToken, env.UPLOAD_TOKEN_SECRET, nowSec);
  if (!token || token.addon_id.startsWith("irori.")) {
    return errorResponse(401, "invalid_upload_token", "Upload token is invalid or expired");
  }

  const authorHmac = await deriveIdentityHmac(
    env.UPVOTE_PEPPER,
    auth.user.provider,
    auth.user.sub,
  );
  if (!(await constantTimeEqual(authorHmac, token.author_hmac))) {
    return errorResponse(403, "upload_token_owner_mismatch", "Upload token belongs to another user");
  }

  // Validate the staged R2 object before claiming ownership in D1.
  const staged = await env.STAGING_BUCKET.head(token.r2_key);
  if (!staged) {
    return errorResponse(
      404,
      "staging_object_missing",
      "Uploaded archive was not found in R2 staging",
    );
  }

  const maxBytes = maxSubmissionBytes(env, token.kind);
  if (
    staged.size <= 0 ||
    staged.size > maxBytes ||
    staged.size !== token.declared_size_bytes
  ) {
    return errorResponse(
      422,
      "staging_size_mismatch",
      "Staged R2 object size does not match declared submission size",
    );
  }

  if (staged.customMetadata?.["expected_sha256"] !== token.expected_sha256) {
    return errorResponse(
      422,
      "staging_metadata_mismatch",
      "Staged R2 object metadata does not match submission token",
    );
  }

  if (staged.checksums?.sha256) {
    const r2Sha256 = hexEncode(new Uint8Array(staged.checksums.sha256));
    if (r2Sha256 !== token.expected_sha256) {
      return errorResponse(
        422,
        "staging_sha256_mismatch",
        "Staged R2 checksum does not match declared SHA-256",
      );
    }
  }

  // Atomically claim ownership in D1 BEFORE calling GitHub so two concurrent
  // first-time submitters for the same addon_id cannot both pass ownership checks.
  await env.DB.prepare(
    `INSERT OR IGNORE INTO addon_authors (addon_id, author_hmac, pr_number, updated_at)
     VALUES (?, ?, NULL, ?)`,
  )
    .bind(token.addon_id, authorHmac, nowSec)
    .run();

  const existing = await env.DB.prepare(
    "SELECT addon_id, author_hmac, pr_number FROM addon_authors WHERE addon_id = ?",
  )
    .bind(token.addon_id)
    .first<AuthorRow>();

  if (!existing || !(await constantTimeEqual(existing.author_hmac, authorHmac))) {
    return errorResponse(
      403,
      "addon_ownership_mismatch",
      "Only the original author can submit updates for this addon_id",
    );
  }

  const manifest: SubmissionManifest = {
    schema_version: 1,
    addon_id: token.addon_id,
    version: token.version,
    kind: token.kind,
    name: token.name,
    description: token.description,
    sha256: token.expected_sha256,
    size_bytes: staged.size,
    r2_staging_key: token.r2_key,
    submitted_at: nowSec,
  };

  const prOutcome = await upsertGitHubSubmissionPr(
    env,
    fetchImpl,
    manifest,
    existing.pr_number ?? token.existing_pr_number,
  );
  if (prOutcome instanceof Response) {
    if (existing.pr_number === null) {
      await env.DB.prepare(
        "DELETE FROM addon_authors WHERE addon_id = ? AND author_hmac = ? AND pr_number IS NULL",
      )
        .bind(token.addon_id, authorHmac)
        .run();
    }
    return prOutcome;
  }

  // Persist ONLY author_hmac (never raw OAuth user ID) and PR number, scoped to owner.
  await env.DB.prepare(
    `UPDATE addon_authors
     SET pr_number = ?, updated_at = ?
     WHERE addon_id = ? AND author_hmac = ?`,
  )
    .bind(prOutcome.prNumber, nowSec, token.addon_id, authorHmac)
    .run();

  return jsonResponse(
    {
      addon_id: token.addon_id,
      version: token.version,
      sha256: token.expected_sha256,
      size_bytes: staged.size,
      r2_key: token.r2_key,
      pr_number: prOutcome.prNumber,
      pr_url: prOutcome.prUrl,
      updated: prOutcome.updated,
    },
    prOutcome.updated ? 200 : 201,
    { "Cache-Control": "no-store" },
  );
}
