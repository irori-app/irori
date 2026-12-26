import type { AuthJwtClaims } from "./crypto.ts";
import { signAuthJwt, verifyAuthJwt } from "./crypto.ts";
import type { Env, FetchLike, OAuthProvider } from "./types.ts";
import { errorResponse, jsonResponse } from "./types.ts";
import {
  BodyTooLargeError,
  InvalidJsonError,
  isValidOAuthProvider,
  parseBoundedJson,
  parsePositiveInt,
} from "./validation.ts";

const DEFAULT_MIN_ACCOUNT_AGE_DAYS = 7;
const DEFAULT_JWT_TTL_SECONDS = 3600;
const DEFAULT_REFRESH_TTL_SECONDS = 30 * 24 * 3600;
const SECONDS_PER_DAY = 86_400;
const DISCORD_EPOCH_MS = 1_420_070_400_000n;

export interface AuthenticatedUser {
  provider: OAuthProvider;
  sub: string;
  accountCreatedAt: number;
  claims: AuthJwtClaims;
}

export type AuthCheckResult =
  | { ok: true; user: AuthenticatedUser }
  | { ok: false; response: Response };

export function minAccountAgeDays(env: Env): number {
  return parsePositiveInt(env.MIN_ACCOUNT_AGE_DAYS, DEFAULT_MIN_ACCOUNT_AGE_DAYS);
}

export function isAccountOldEnough(
  accountCreatedAtSec: number,
  nowSec: number,
  minDays: number,
): boolean {
  if (!Number.isFinite(accountCreatedAtSec) || accountCreatedAtSec <= 0) {
    return false;
  }
  return nowSec - accountCreatedAtSec >= minDays * SECONDS_PER_DAY;
}

/**
 * Derive Discord account creation timestamp (Unix seconds) from a Discord snowflake ID.
 */
export function discordSnowflakeCreatedAtSec(snowflake: string): number | null {
  if (!/^[0-9]{15,22}$/.test(snowflake)) {
    return null;
  }
  try {
    const ms = (BigInt(snowflake) >> 22n) + DISCORD_EPOCH_MS;
    const sec = Number(ms / 1000n);
    return Number.isFinite(sec) && sec > 0 ? sec : null;
  } catch {
    return null;
  }
}

export function extractBearerToken(request: Request): string | null {
  const header = request.headers.get("Authorization");
  if (!header) {
    return null;
  }
  const match = /^Bearer\s+([^\s]+)$/i.exec(header.trim());
  return match?.[1] ?? null;
}

/**
 * Verify a request's Bearer JWT and enforce the >= 7-day OAuth account age gate.
 */
export async function authenticateRequest(
  request: Request,
  env: Env,
  nowSec: number,
): Promise<AuthCheckResult> {
  const token = extractBearerToken(request);
  if (!token) {
    return {
      ok: false,
      response: errorResponse(401, "missing_authorization", "Bearer token required"),
    };
  }

  const claims = await verifyAuthJwt(token, env.JWT_SIGNING_KEY, nowSec, "access");
  if (!claims) {
    return {
      ok: false,
      response: errorResponse(401, "invalid_token", "Access token is invalid or expired"),
    };
  }

  const requiredDays = minAccountAgeDays(env);
  if (!isAccountOldEnough(claims.account_created_at, nowSec, requiredDays)) {
    return {
      ok: false,
      response: errorResponse(
        403,
        "account_too_new",
        `OAuth account must be at least ${requiredDays} days old`,
        { min_account_age_days: requiredDays },
      ),
    };
  }

  return {
    ok: true,
    user: {
      provider: claims.provider,
      sub: claims.sub,
      accountCreatedAt: claims.account_created_at,
      claims,
    },
  };
}

interface ProviderIdentity {
  providerUserId: string;
  accountCreatedAtSec: number;
}

async function exchangeGitHubOAuth(
  code: string,
  redirectUri: string | undefined,
  env: Env,
  fetchImpl: FetchLike,
): Promise<ProviderIdentity | Response> {
  if (!env.GITHUB_OAUTH_CLIENT_ID || !env.GITHUB_OAUTH_CLIENT_SECRET) {
    return errorResponse(503, "oauth_provider_unconfigured", "GitHub OAuth is not configured");
  }

  const tokenBody: Record<string, string> = {
    client_id: env.GITHUB_OAUTH_CLIENT_ID,
    client_secret: env.GITHUB_OAUTH_CLIENT_SECRET,
    code,
  };
  if (redirectUri) {
    tokenBody["redirect_uri"] = redirectUri;
  }

  const tokenRes = await fetchImpl("https://github.com/login/oauth/access_token", {
    method: "POST",
    headers: {
      Accept: "application/json",
      "Content-Type": "application/json",
      "User-Agent": "irori-addons-edge",
    },
    body: JSON.stringify(tokenBody),
  });
  if (!tokenRes.ok) {
    return errorResponse(502, "oauth_exchange_failed", "GitHub token exchange failed");
  }

  const tokenJson = (await tokenRes.json()) as Record<string, unknown>;
  const accessToken = tokenJson["access_token"];
  if (typeof accessToken !== "string" || accessToken.length === 0) {
    return errorResponse(401, "oauth_code_rejected", "GitHub rejected the authorization code");
  }

  const userRes = await fetchImpl("https://api.github.com/user", {
    method: "GET",
    headers: {
      Authorization: `Bearer ${accessToken}`,
      Accept: "application/vnd.github+json",
      "User-Agent": "irori-addons-edge",
    },
  });
  if (!userRes.ok) {
    return errorResponse(502, "oauth_profile_failed", "Unable to fetch GitHub user profile");
  }

  const userJson = (await userRes.json()) as Record<string, unknown>;
  const rawId = userJson["id"];
  const rawCreatedAt = userJson["created_at"];
  if (
    (typeof rawId !== "number" && typeof rawId !== "string") ||
    typeof rawCreatedAt !== "string"
  ) {
    return errorResponse(502, "oauth_profile_invalid", "GitHub profile missing id or created_at");
  }

  const parsedMs = Date.parse(rawCreatedAt);
  if (!Number.isFinite(parsedMs)) {
    return errorResponse(502, "oauth_profile_invalid", "Invalid GitHub created_at timestamp");
  }

  return {
    providerUserId: String(rawId),
    accountCreatedAtSec: Math.floor(parsedMs / 1000),
  };
}

async function exchangeDiscordOAuth(
  code: string,
  redirectUri: string | undefined,
  env: Env,
  fetchImpl: FetchLike,
): Promise<ProviderIdentity | Response> {
  if (!env.DISCORD_OAUTH_CLIENT_ID || !env.DISCORD_OAUTH_CLIENT_SECRET) {
    return errorResponse(503, "oauth_provider_unconfigured", "Discord OAuth is not configured");
  }

  const form = new URLSearchParams({
    client_id: env.DISCORD_OAUTH_CLIENT_ID,
    client_secret: env.DISCORD_OAUTH_CLIENT_SECRET,
    grant_type: "authorization_code",
    code,
  });
  if (redirectUri) {
    form.set("redirect_uri", redirectUri);
  }

  const tokenRes = await fetchImpl("https://discord.com/api/oauth2/token", {
    method: "POST",
    headers: {
      "Content-Type": "application/x-www-form-urlencoded",
      Accept: "application/json",
      "User-Agent": "irori-addons-edge",
    },
    body: form.toString(),
  });
  if (!tokenRes.ok) {
    return errorResponse(502, "oauth_exchange_failed", "Discord token exchange failed");
  }

  const tokenJson = (await tokenRes.json()) as Record<string, unknown>;
  const accessToken = tokenJson["access_token"];
  if (typeof accessToken !== "string" || accessToken.length === 0) {
    return errorResponse(401, "oauth_code_rejected", "Discord rejected the authorization code");
  }

  const userRes = await fetchImpl("https://discord.com/api/users/@me", {
    method: "GET",
    headers: {
      Authorization: `Bearer ${accessToken}`,
      Accept: "application/json",
      "User-Agent": "irori-addons-edge",
    },
  });
  if (!userRes.ok) {
    return errorResponse(502, "oauth_profile_failed", "Unable to fetch Discord user profile");
  }

  const userJson = (await userRes.json()) as Record<string, unknown>;
  const rawId = userJson["id"];
  if (typeof rawId !== "string") {
    return errorResponse(502, "oauth_profile_invalid", "Discord profile missing user id");
  }

  const createdAtSec = discordSnowflakeCreatedAtSec(rawId);
  if (createdAtSec === null) {
    return errorResponse(502, "oauth_profile_invalid", "Invalid Discord snowflake id");
  }

  return {
    providerUserId: rawId,
    accountCreatedAtSec: createdAtSec,
  };
}

/**
 * `POST /v1/auth/oauth/callback`
 *
 * Exchanges a GitHub or Discord OAuth authorization code, verifies account age
 * is at least 7 days (rejecting younger accounts with `403`), and mints a
 * short-lived access JWT plus refresh JWT for storage in client `irori-secrets`.
 */
export async function handleOAuthCallback(
  request: Request,
  env: Env,
  nowSec: number,
  fetchImpl: FetchLike,
): Promise<Response> {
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

  const provider = body["provider"];
  const code = body["code"];
  const redirectUri = body["redirect_uri"];

  if (!isValidOAuthProvider(provider)) {
    return errorResponse(400, "invalid_provider", "Provider must be github or discord");
  }
  if (typeof code !== "string" || code.trim().length === 0 || code.length > 512) {
    return errorResponse(400, "invalid_code", "Authorization code is required");
  }
  if (redirectUri !== undefined && (typeof redirectUri !== "string" || redirectUri.length > 512)) {
    return errorResponse(400, "invalid_redirect_uri", "redirect_uri must be a string");
  }

  const identity =
    provider === "github"
      ? await exchangeGitHubOAuth(code, redirectUri, env, fetchImpl)
      : await exchangeDiscordOAuth(code, redirectUri, env, fetchImpl);

  if (identity instanceof Response) {
    return identity;
  }

  const requiredDays = minAccountAgeDays(env);
  if (!isAccountOldEnough(identity.accountCreatedAtSec, nowSec, requiredDays)) {
    return errorResponse(
      403,
      "account_too_new",
      `OAuth account must be at least ${requiredDays} days old`,
      { min_account_age_days: requiredDays },
    );
  }

  const accessTtl = parsePositiveInt(env.JWT_TTL_SECONDS, DEFAULT_JWT_TTL_SECONDS);
  const refreshTtl = parsePositiveInt(env.REFRESH_TTL_SECONDS, DEFAULT_REFRESH_TTL_SECONDS);

  const [accessToken, refreshToken] = await Promise.all([
    signAuthJwt(
      {
        sub: identity.providerUserId,
        provider,
        account_created_at: identity.accountCreatedAtSec,
        token_type: "access",
        iat: nowSec,
        exp: nowSec + accessTtl,
      },
      env.JWT_SIGNING_KEY,
    ),
    signAuthJwt(
      {
        sub: identity.providerUserId,
        provider,
        account_created_at: identity.accountCreatedAtSec,
        token_type: "refresh",
        iat: nowSec,
        exp: nowSec + refreshTtl,
      },
      env.JWT_SIGNING_KEY,
    ),
  ]);

  return jsonResponse(
    {
      token_type: "Bearer",
      access_token: accessToken,
      expires_in: accessTtl,
      refresh_token: refreshToken,
      refresh_expires_in: refreshTtl,
      provider,
    },
    200,
    { "Cache-Control": "no-store" },
  );
}

/**
 * `POST /v1/auth/refresh`
 *
 * Exchanges a valid refresh JWT for a new short-lived access JWT.
 */
export async function handleTokenRefresh(
  request: Request,
  env: Env,
  nowSec: number,
): Promise<Response> {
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

  const refreshToken = body["refresh_token"];
  if (typeof refreshToken !== "string" || refreshToken.length === 0) {
    return errorResponse(400, "missing_refresh_token", "refresh_token is required");
  }

  const claims = await verifyAuthJwt(refreshToken, env.JWT_SIGNING_KEY, nowSec, "refresh");
  if (!claims) {
    return errorResponse(401, "invalid_refresh_token", "Refresh token is invalid or expired");
  }

  const requiredDays = minAccountAgeDays(env);
  if (!isAccountOldEnough(claims.account_created_at, nowSec, requiredDays)) {
    return errorResponse(
      403,
      "account_too_new",
      `OAuth account must be at least ${requiredDays} days old`,
      { min_account_age_days: requiredDays },
    );
  }

  const accessTtl = parsePositiveInt(env.JWT_TTL_SECONDS, DEFAULT_JWT_TTL_SECONDS);
  const accessToken = await signAuthJwt(
    {
      sub: claims.sub,
      provider: claims.provider,
      account_created_at: claims.account_created_at,
      token_type: "access",
      iat: nowSec,
      exp: nowSec + accessTtl,
    },
    env.JWT_SIGNING_KEY,
  );

  return jsonResponse(
    {
      token_type: "Bearer",
      access_token: accessToken,
      expires_in: accessTtl,
      provider: claims.provider,
    },
    200,
    { "Cache-Control": "no-store" },
  );
}
