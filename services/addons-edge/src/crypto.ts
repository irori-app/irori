import type { AddonKind, OAuthProvider } from "./types.ts";

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();

export const JWT_ISSUER = "addons.irori.app";
export const JWT_AUDIENCE = "irori-addons";

export interface AuthJwtClaims {
  iss: string;
  aud: string;
  sub: string;
  provider: OAuthProvider;
  account_created_at: number;
  token_type: "access" | "refresh";
  iat: number;
  exp: number;
  jti: string;
}

export interface UploadTokenClaims {
  addon_id: string;
  version: string;
  kind: AddonKind;
  name: string;
  description: string;
  expected_sha256: string;
  declared_size_bytes: number;
  author_hmac: string;
  r2_key: string;
  existing_pr_number: number | null;
  iat: number;
  exp: number;
  nonce: string;
}

interface CloudflareSubtleCrypto extends SubtleCrypto {
  timingSafeEqual?: (a: ArrayBuffer | ArrayBufferView, b: ArrayBuffer | ArrayBufferView) => boolean;
}

export function hexEncode(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    out += bytes[i]!.toString(16).padStart(2, "0");
  }
  return out;
}

export function randomHex(byteLength: number): string {
  const bytes = new Uint8Array(byteLength);
  crypto.getRandomValues(bytes);
  return hexEncode(bytes);
}

export function base64UrlEncode(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i++) {
    binary += String.fromCharCode(bytes[i]!);
  }
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

export function base64UrlEncodeString(input: string): string {
  return base64UrlEncode(textEncoder.encode(input));
}

export function base64UrlDecode(input: string): Uint8Array | null {
  if (!/^[A-Za-z0-9_-]*$/.test(input)) {
    return null;
  }
  const padded = input + "=".repeat((4 - (input.length % 4)) % 4);
  const base64 = padded.replace(/-/g, "+").replace(/_/g, "/");
  try {
    const binary = atob(base64);
    const out = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
      out[i] = binary.charCodeAt(i);
    }
    return out;
  } catch {
    return null;
  }
}

export async function sha256Bytes(input: Uint8Array | string): Promise<Uint8Array> {
  const data = typeof input === "string" ? textEncoder.encode(input) : input;
  const buf = new Uint8Array(data.byteLength);
  buf.set(data);
  const digest = await crypto.subtle.digest("SHA-256", buf);
  return new Uint8Array(digest);
}

export async function sha256Hex(input: Uint8Array | string): Promise<string> {
  return hexEncode(await sha256Bytes(input));
}

async function importHmacKey(secret: string): Promise<CryptoKey> {
  return crypto.subtle.importKey(
    "raw",
    textEncoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
}

export async function hmacSha256Bytes(secret: string, message: string): Promise<Uint8Array> {
  const key = await importHmacKey(secret);
  const sig = await crypto.subtle.sign("HMAC", key, textEncoder.encode(message));
  return new Uint8Array(sig);
}

export async function hmacSha256Hex(secret: string, message: string): Promise<string> {
  return hexEncode(await hmacSha256Bytes(secret, message));
}

/**
 * Constant-time equality over arbitrary strings or byte arrays.
 * Hashes both inputs to fixed 32-byte SHA-256 digests first so length
 * differences never short-circuit via timing.
 */
export async function constantTimeEqual(
  a: Uint8Array | string,
  b: Uint8Array | string,
): Promise<boolean> {
  const [hashA, hashB] = await Promise.all([sha256Bytes(a), sha256Bytes(b)]);
  const subtle = crypto.subtle as CloudflareSubtleCrypto;
  if (typeof subtle.timingSafeEqual === "function") {
    return subtle.timingSafeEqual(hashA, hashB);
  }
  let diff = 0;
  for (let i = 0; i < hashA.length; i++) {
    diff |= hashA[i]! ^ hashB[i]!;
  }
  return diff === 0;
}

/**
 * Derive the privacy-preserving D1 identity HMAC (`HMAC-SHA256(pepper, provider:user_id)`).
 * Raw OAuth user IDs are never stored in D1.
 */
export async function deriveIdentityHmac(
  pepper: string,
  provider: OAuthProvider,
  providerUserId: string,
): Promise<string> {
  return hmacSha256Hex(pepper, `${provider}:${providerUserId}`);
}

export async function signHs256Token<T extends object>(
  payload: T,
  secret: string,
): Promise<string> {
  const headerB64 = base64UrlEncodeString(JSON.stringify({ alg: "HS256", typ: "JWT" }));
  const payloadB64 = base64UrlEncodeString(JSON.stringify(payload));
  const signingInput = `${headerB64}.${payloadB64}`;
  const signature = await hmacSha256Bytes(secret, signingInput);
  return `${signingInput}.${base64UrlEncode(signature)}`;
}

async function verifyHs256Raw(
  token: string,
  secret: string,
): Promise<Record<string, unknown> | null> {
  const parts = token.split(".");
  if (parts.length !== 3) {
    return null;
  }
  const [headerB64, payloadB64, sigB64] = parts;
  if (!headerB64 || !payloadB64 || !sigB64) {
    return null;
  }

  const headerBytes = base64UrlDecode(headerB64);
  const payloadBytes = base64UrlDecode(payloadB64);
  const providedSig = base64UrlDecode(sigB64);
  if (!headerBytes || !payloadBytes || !providedSig) {
    return null;
  }

  let header: unknown;
  let payload: unknown;
  try {
    header = JSON.parse(textDecoder.decode(headerBytes));
    payload = JSON.parse(textDecoder.decode(payloadBytes));
  } catch {
    return null;
  }

  if (
    header === null ||
    typeof header !== "object" ||
    (header as Record<string, unknown>)["alg"] !== "HS256" ||
    payload === null ||
    typeof payload !== "object" ||
    Array.isArray(payload)
  ) {
    return null;
  }

  const expectedSig = await hmacSha256Bytes(secret, `${headerB64}.${payloadB64}`);
  if (providedSig.byteLength !== expectedSig.byteLength) {
    return null;
  }
  const valid = await constantTimeEqual(providedSig, expectedSig);
  if (!valid) {
    return null;
  }

  return payload as Record<string, unknown>;
}

export async function signAuthJwt(
  claims: Omit<AuthJwtClaims, "iss" | "aud" | "jti">,
  secret: string,
): Promise<string> {
  const fullClaims: AuthJwtClaims = {
    iss: JWT_ISSUER,
    aud: JWT_AUDIENCE,
    jti: crypto.randomUUID(),
    ...claims,
  };
  return signHs256Token(fullClaims, secret);
}

export async function verifyAuthJwt(
  token: string,
  secret: string,
  nowSec: number,
  expectedType: "access" | "refresh" = "access",
): Promise<AuthJwtClaims | null> {
  const raw = await verifyHs256Raw(token, secret);
  if (!raw) {
    return null;
  }

  const iss = raw["iss"];
  const aud = raw["aud"];
  const sub = raw["sub"];
  const provider = raw["provider"];
  const accountCreatedAt = raw["account_created_at"];
  const tokenType = raw["token_type"];
  const iat = raw["iat"];
  const exp = raw["exp"];
  const jti = raw["jti"];

  if (
    iss !== JWT_ISSUER ||
    aud !== JWT_AUDIENCE ||
    typeof sub !== "string" ||
    sub.length === 0 ||
    (provider !== "github" && provider !== "discord") ||
    typeof accountCreatedAt !== "number" ||
    !Number.isFinite(accountCreatedAt) ||
    tokenType !== expectedType ||
    typeof iat !== "number" ||
    typeof exp !== "number" ||
    typeof jti !== "string" ||
    jti.length === 0
  ) {
    return null;
  }

  if (exp <= nowSec || iat > nowSec + 60) {
    return null;
  }

  return {
    iss,
    aud,
    sub,
    provider,
    account_created_at: accountCreatedAt,
    token_type: expectedType,
    iat,
    exp,
    jti,
  };
}

export async function signUploadToken(
  claims: UploadTokenClaims,
  secret: string,
): Promise<string> {
  return signHs256Token(claims, secret);
}

export async function verifyUploadToken(
  token: string,
  secret: string,
  nowSec: number,
): Promise<UploadTokenClaims | null> {
  const raw = await verifyHs256Raw(token, secret);
  if (!raw) {
    return null;
  }

  const addonId = raw["addon_id"];
  const version = raw["version"];
  const kind = raw["kind"];
  const name = raw["name"];
  const description = raw["description"];
  const expectedSha256 = raw["expected_sha256"];
  const declaredSizeBytes = raw["declared_size_bytes"];
  const authorHmac = raw["author_hmac"];
  const r2Key = raw["r2_key"];
  const existingPrNumber = raw["existing_pr_number"];
  const iat = raw["iat"];
  const exp = raw["exp"];
  const nonce = raw["nonce"];

  if (
    typeof addonId !== "string" ||
    typeof version !== "string" ||
    (kind !== "pack" && kind !== "extension") ||
    typeof name !== "string" ||
    typeof description !== "string" ||
    typeof expectedSha256 !== "string" ||
    typeof declaredSizeBytes !== "number" ||
    !Number.isInteger(declaredSizeBytes) ||
    declaredSizeBytes <= 0 ||
    typeof authorHmac !== "string" ||
    typeof r2Key !== "string" ||
    (existingPrNumber !== null &&
      (typeof existingPrNumber !== "number" || !Number.isInteger(existingPrNumber))) ||
    typeof iat !== "number" ||
    typeof exp !== "number" ||
    typeof nonce !== "string"
  ) {
    return null;
  }

  if (exp <= nowSec || iat > nowSec + 60) {
    return null;
  }

  return {
    addon_id: addonId,
    version,
    kind,
    name,
    description,
    expected_sha256: expectedSha256,
    declared_size_bytes: declaredSizeBytes,
    author_hmac: authorHmac,
    r2_key: r2Key,
    existing_pr_number: existingPrNumber,
    iat,
    exp,
    nonce,
  };
}
