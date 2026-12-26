/**
 * Privacy-preserving IP subnet prefix extraction.
 *
 * Extracts only `/24` for IPv4 (including IPv4-mapped IPv6 `::ffff:a.b.c.d`)
 * and `/48` for IPv6 so host bits and raw IPs are immediately discarded before
 * hashing with the volatile in-memory daily salt.
 */

function parseIpv4Octets(raw: string): [number, number, number, number] | null {
  const parts = raw.split(".");
  if (parts.length !== 4) {
    return null;
  }
  const octets: number[] = [];
  for (const part of parts) {
    if (!/^(?:0|[1-9][0-9]{0,2})$/.test(part)) {
      return null;
    }
    const n = Number.parseInt(part, 10);
    if (n < 0 || n > 255) {
      return null;
    }
    octets.push(n);
  }
  return [octets[0]!, octets[1]!, octets[2]!, octets[3]!];
}

function parseIpv6Hextets(raw: string): number[] | null {
  // Strip optional zone ID (e.g. %eth0)
  const zoneIdx = raw.indexOf("%");
  const addr = zoneIdx === -1 ? raw : raw.slice(0, zoneIdx);

  const doubleColonParts = addr.split("::");
  if (doubleColonParts.length > 2) {
    return null;
  }

  const expandSegment = (segment: string): number[] | null => {
    if (segment === "") {
      return [];
    }
    const items = segment.split(":");
    const out: number[] = [];
    for (let i = 0; i < items.length; i++) {
      const item = items[i]!;
      // Allow trailing embedded IPv4 address (e.g. ::ffff:203.0.113.42)
      if (item.includes(".")) {
        if (i !== items.length - 1) {
          return null;
        }
        const octets = parseIpv4Octets(item);
        if (!octets) {
          return null;
        }
        out.push((octets[0] << 8) | octets[1]);
        out.push((octets[2] << 8) | octets[3]);
      } else {
        if (!/^[0-9a-fA-F]{1,4}$/.test(item)) {
          return null;
        }
        out.push(Number.parseInt(item, 16));
      }
    }
    return out;
  };

  if (doubleColonParts.length === 1) {
    const hextets = expandSegment(doubleColonParts[0]!);
    return hextets && hextets.length === 8 ? hextets : null;
  }

  const left = expandSegment(doubleColonParts[0]!);
  const right = expandSegment(doubleColonParts[1]!);
  if (!left || !right) {
    return null;
  }
  const missing = 8 - (left.length + right.length);
  if (missing < 1) {
    return null;
  }
  return [...left, ...new Array<number>(missing).fill(0), ...right];
}

/**
 * Convert a raw IP string into a coarse subnet prefix:
 * - IPv4 -> `ipv4:<a.b.c>.0/24`
 * - IPv4-mapped IPv6 (`::ffff:a.b.c.d`) -> `ipv4:<a.b.c>.0/24`
 * - IPv6 -> `ipv6:<h0>:<h1>:<h2>::/48` (lowercase 4-digit hex hextets)
 * Returns `null` if the input is not a valid IPv4 or IPv6 literal.
 */
export function extractSubnetPrefix(rawIp: string | null | undefined): string | null {
  if (!rawIp) {
    return null;
  }
  const trimmed = rawIp.trim();
  if (trimmed.length === 0 || trimmed.length > 64) {
    return null;
  }

  // Strip optional brackets around IPv6 literal
  const unwrapped =
    trimmed.startsWith("[") && trimmed.endsWith("]") ? trimmed.slice(1, -1) : trimmed;

  if (!unwrapped.includes(":")) {
    const octets = parseIpv4Octets(unwrapped);
    if (!octets) {
      return null;
    }
    return `ipv4:${octets[0]}.${octets[1]}.${octets[2]}.0/24`;
  }

  const hextets = parseIpv6Hextets(unwrapped);
  if (!hextets) {
    return null;
  }

  // Normalize IPv4-mapped IPv6 (`::ffff:a.b.c.d`) to IPv4 /24
  if (
    hextets[0] === 0 &&
    hextets[1] === 0 &&
    hextets[2] === 0 &&
    hextets[3] === 0 &&
    hextets[4] === 0 &&
    hextets[5] === 0xffff
  ) {
    const a = (hextets[6]! >>> 8) & 0xff;
    const b = hextets[6]! & 0xff;
    const c = (hextets[7]! >>> 8) & 0xff;
    return `ipv4:${a}.${b}.${c}.0/24`;
  }

  const h0 = hextets[0]!.toString(16).padStart(4, "0");
  const h1 = hextets[1]!.toString(16).padStart(4, "0");
  const h2 = hextets[2]!.toString(16).padStart(4, "0");
  return `ipv6:${h0}:${h1}:${h2}::/48`;
}

/**
 * Extract the client IP from Cloudflare's trusted header (`CF-Connecting-IP`),
 * falling back to the first `X-Forwarded-For` entry only when absent.
 */
export function extractClientIp(request: Request): string | null {
  const cfIp = request.headers.get("CF-Connecting-IP");
  if (cfIp && cfIp.trim().length > 0) {
    return cfIp.trim();
  }
  const xff = request.headers.get("X-Forwarded-For");
  if (xff) {
    const first = xff.split(",")[0]?.trim();
    if (first && first.length > 0) {
      return first;
    }
  }
  return null;
}
