import { describe, expect, test } from "bun:test";
import { discordSnowflakeCreatedAtSec } from "../src/auth.ts";
import { constantTimeEqual, sha256Hex } from "../src/crypto.ts";
import { extractSubnetPrefix } from "../src/ip.ts";
import { StreamingSha256 } from "../src/sha256.ts";
import { isValidAddonId } from "../src/validation.ts";

describe("validation: isValidAddonId", () => {
  test("accepts valid reverse-DNS hub addon IDs", () => {
    expect(isValidAddonId("community.midnight-shelf")).toBe(true);
    expect(isValidAddonId("io.github.alice.ember_dusk")).toBe(true);
    expect(isValidAddonId("org.irori.store-sample2")).toBe(true);
  });

  test("rejects local.*, malformed, uppercase, and oversized IDs", () => {
    expect(isValidAddonId("")).toBe(false);
    expect(isValidAddonId("single")).toBe(false);
    expect(isValidAddonId("local.ember-dusk")).toBe(false);
    expect(isValidAddonId(".leading.dot")).toBe(false);
    expect(isValidAddonId("trailing.dot.")).toBe(false);
    expect(isValidAddonId("double..dot")).toBe(false);
    expect(isValidAddonId("Upper.Case")).toBe(false);
    expect(isValidAddonId("community.-leading-hyphen")).toBe(false);
    expect(isValidAddonId("community.trailing-hyphen-")).toBe(false);
    expect(isValidAddonId("community.slash/inject")).toBe(false);
    expect(isValidAddonId(`a.${"b".repeat(95)}`)).toBe(false);
  });
});

describe("ip: extractSubnetPrefix", () => {
  test("truncates IPv4 addresses to /24", () => {
    expect(extractSubnetPrefix("203.0.113.42")).toBe("ipv4:203.0.113.0/24");
    expect(extractSubnetPrefix("203.0.113.1")).toBe("ipv4:203.0.113.0/24");
    expect(extractSubnetPrefix("10.0.5.255")).toBe("ipv4:10.0.5.0/24");
  });

  test("normalizes IPv4-mapped IPv6 to IPv4 /24", () => {
    expect(extractSubnetPrefix("::ffff:203.0.113.99")).toBe("ipv4:203.0.113.0/24");
    expect(extractSubnetPrefix("0:0:0:0:0:ffff:203.0.113.1")).toBe("ipv4:203.0.113.0/24");
  });

  test("truncates IPv6 addresses to /48", () => {
    expect(extractSubnetPrefix("2001:db8:abcd:1234::5")).toBe("ipv6:2001:0db8:abcd::/48");
    expect(extractSubnetPrefix("2001:0DB8:ABCD:ffff:1:2:3:4")).toBe("ipv6:2001:0db8:abcd::/48");
    expect(extractSubnetPrefix("[2001:db8:1::9]")).toBe("ipv6:2001:0db8:0001::/48");
    expect(extractSubnetPrefix("fe80::1%eth0")).toBe("ipv6:fe80:0000:0000::/48");
  });

  test("rejects malformed IPs", () => {
    expect(extractSubnetPrefix("")).toBeNull();
    expect(extractSubnetPrefix("999.0.0.1")).toBeNull();
    expect(extractSubnetPrefix("not-an-ip")).toBeNull();
    expect(extractSubnetPrefix("2001:db8:::1")).toBeNull();
  });
});

describe("crypto: StreamingSha256 and constantTimeEqual", () => {
  test("StreamingSha256 matches Web Crypto SHA-256 across boundary sizes and chunk splits", async () => {
    const sizes = [0, 1, 55, 56, 63, 64, 65, 128, 4097, 131_072];
    for (const size of sizes) {
      const payload = new Uint8Array(size);
      for (let i = 0; i < size; i++) {
        payload[i] = (i * 31 + 17) & 0xff;
      }

      const expected = await sha256Hex(payload);
      const hasher = new StreamingSha256();
      // Feed in awkward prime-sized chunks to test internal buffering.
      let offset = 0;
      while (offset < payload.length) {
        const end = Math.min(offset + 37, payload.length);
        hasher.update(payload.subarray(offset, end));
        offset = end;
      }
      expect(hasher.digestHex()).toBe(expected);
    }
  });

  test("constantTimeEqual handles equal, unequal, and mismatched-length values", async () => {
    expect(await constantTimeEqual("abc", "abc")).toBe(true);
    expect(await constantTimeEqual("abc", "abd")).toBe(false);
    expect(await constantTimeEqual("short", "much-longer-string")).toBe(false);
  });

  test("discordSnowflakeCreatedAtSec decodes Discord epoch accurately", () => {
    // 2026-03-01T00:00:00Z in ms -> Discord snowflake
    const targetMs = Date.UTC(2026, 2, 1, 0, 0, 0);
    const snowflake = ((BigInt(targetMs) - 1_420_070_400_000n) << 22n) | 12345n;
    expect(discordSnowflakeCreatedAtSec(snowflake.toString())).toBe(Math.floor(targetMs / 1000));
    expect(discordSnowflakeCreatedAtSec("invalid")).toBeNull();
  });
});
