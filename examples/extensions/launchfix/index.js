/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Opt-in Launchfix extension for Irori (`game_page_section` slot).
// Fetches community-tested Proton launch options from gab496218-ui/launchfix
// via mediated host.http.fetch, caches lookups and directory index in host.kv,
// and exposes a safe copy-to-clipboard action without modifying Steam files.

const REPO_OWNER = "gab496218-ui";
const REPO_NAME = "launchfix";
const REPO_BRANCH = "main";
const FIXES_DIR = "launchfix/fixes";

const RAW_BASE = `https://raw.githubusercontent.com/${REPO_OWNER}/${REPO_NAME}/${REPO_BRANCH}/${FIXES_DIR}`;
const API_INDEX_URL = `https://api.github.com/repos/${REPO_OWNER}/${REPO_NAME}/contents/${FIXES_DIR}`;
const GITHUB_BLOB_BASE = `https://github.com/${REPO_OWNER}/${REPO_NAME}/blob/${REPO_BRANCH}/${FIXES_DIR}`;

const KV_INDEX_KEY = "launchfix:v1:index";
const KV_FIX_PREFIX = "launchfix:v1:fix:";
const HIT_TTL_MS = 24 * 60 * 60 * 1000;
const MISS_TTL_MS = 6 * 60 * 60 * 1000;
const INDEX_TTL_MS = 24 * 60 * 60 * 1000;
const MAX_FIELD_CHARS = 480;

function clipText(value, limit) {
  const s = String(value || "").trim();
  if (s.length <= limit) {
    return s;
  }
  return s.slice(0, Math.max(0, limit - 1)).trimEnd() + "…";
}

function isSafeHttpsUrl(raw) {
  if (typeof raw !== "string") {
    return false;
  }
  const s = raw.trim();
  if (!s.startsWith("https://") || /\s/.test(s)) {
    return false;
  }
  const rest = s.slice("https://".length);
  const authority = rest.split(/[/?#]/)[0] || "";
  return authority.length > 0 && !authority.includes("@") && !authority.includes("\\");
}

function stripYamlComment(raw) {
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (ch === "'" && !inDouble) {
      inSingle = !inSingle;
    } else if (ch === '"' && !inSingle && raw[i - 1] !== "\\") {
      inDouble = !inDouble;
    } else if (ch === "#" && !inSingle && !inDouble) {
      if (i === 0 || /\s/.test(raw[i - 1])) {
        return raw.slice(0, i).trim();
      }
    }
  }
  return raw.trim();
}

function unquoteYaml(raw) {
  const s = stripYamlComment(raw);
  if (s.length >= 2 && s.startsWith('"') && s.endsWith('"')) {
    return s
      .slice(1, -1)
      .replace(/\\"/g, '"')
      .replace(/\\n/g, "\n")
      .replace(/\\\\/g, "\\");
  }
  if (s.length >= 2 && s.startsWith("'") && s.endsWith("'")) {
    return s.slice(1, -1).replace(/''/g, "'");
  }
  return s;
}

function parseKeyValue(line) {
  const idx = line.indexOf(":");
  if (idx <= 0) {
    return null;
  }
  const key = line.slice(0, idx).trim().toLowerCase().replace(/-/g, "_");
  if (!/^[a-z0-9_]+$/.test(key)) {
    return null;
  }
  return { key, rawValue: line.slice(idx + 1).trim() };
}

function assignField(target, key, value) {
  if (!value) {
    return;
  }
  if (key === "launch_options" || key === "launch_option" || key === "options") {
    if (!target.launch_options) {
      target.launch_options = value;
    }
  } else if (key === "proton" || key === "proton_version" || key === "compat_tool") {
    if (!target.proton) {
      target.proton = value;
    }
  } else if (key === "notes" || key === "note" || key === "description" || key === "summary") {
    if (!target.notes) {
      target.notes = value;
    }
  } else if (key === "source" || key === "reference" || key === "url") {
    if (!target.source && isSafeHttpsUrl(value)) {
      target.source = value;
    }
  } else if (key === "tested_on" || key === "tested" || key === "hardware" || key === "distro") {
    if (!target.tested_on) {
      target.tested_on = value;
    }
  } else if (key === "status" || key === "verified") {
    if (!target.status) {
      target.status = value;
    }
  } else if (key === "name" || key === "game" || key === "title") {
    if (!target.name) {
      target.name = value;
    }
  }
}

function parseLaunchfixYaml(yamlText) {
  const result = {
    name: "",
    launch_options: "",
    proton: "",
    notes: "",
    source: "",
    tested_on: "",
    status: "",
  };
  const lines = String(yamlText || "").split(/\r?\n/);
  let blockKey = null;
  let blockIndent = 0;
  let blockLines = [];

  const flushBlock = () => {
    if (blockKey && blockLines.length > 0) {
      assignField(result, blockKey, blockLines.join(" ").trim());
    }
    blockKey = null;
    blockIndent = 0;
    blockLines = [];
  };

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    const indent = rawLine.length - rawLine.trimStart().length;

    if (blockKey) {
      if (trimmed.length === 0) {
        continue;
      }
      if (indent > blockIndent) {
        blockLines.push(trimmed);
        continue;
      }
      flushBlock();
    }

    if (trimmed.length === 0 || trimmed.startsWith("#") || trimmed === "---" || trimmed === "...") {
      continue;
    }

    const normalized = trimmed.startsWith("- ") ? trimmed.slice(2).trim() : trimmed;
    const kv = parseKeyValue(normalized);
    if (!kv) {
      continue;
    }

    if (kv.rawValue === "|" || kv.rawValue === ">" || kv.rawValue === "|-" || kv.rawValue === ">-") {
      blockKey = kv.key;
      blockIndent = indent;
      blockLines = [];
      continue;
    }

    const val = unquoteYaml(kv.rawValue);
    if (val.length > 0) {
      assignField(result, kv.key, val);
    }
  }
  flushBlock();

  if (!result.launch_options) {
    return null;
  }
  return result;
}

async function kvReadJson(key) {
  try {
    const res = await irori.callHost("host.kv.get", { key });
    if (!res || typeof res.value !== "string" || res.value.length === 0) {
      return null;
    }
    return JSON.parse(res.value);
  } catch (_err) {
    return null;
  }
}

async function kvWriteJson(key, value) {
  try {
    await irori.callHost("host.kv.set", { key, value: JSON.stringify(value) });
  } catch (_err) {
    // Cache write failures are non-fatal.
  }
}

async function loadAvailableAppIds() {
  const now = Date.now();
  const cached = await kvReadJson(KV_INDEX_KEY);
  if (cached && Array.isArray(cached.ids) && now - Number(cached.fetched_at || 0) < INDEX_TTL_MS) {
    return new Set(cached.ids);
  }

  try {
    const resp = await irori.callHost("host.http.fetch", {
      url: API_INDEX_URL,
      method: "GET",
      headers: {
        Accept: "application/vnd.github+json",
      },
      timeout_ms: 2000,
    });
    if (resp && resp.status === 200 && typeof resp.body === "string") {
      const entries = JSON.parse(resp.body);
      if (Array.isArray(entries)) {
        const ids = [];
        for (const item of entries) {
          if (item && typeof item.name === "string") {
            const m = /^(\d+)\.ya?ml$/i.exec(item.name);
            if (m) {
              ids.push(m[1]);
            }
          }
        }
        await kvWriteJson(KV_INDEX_KEY, { fetched_at: now, ids });
        return new Set(ids);
      }
    }
  } catch (_err) {
    // Fall back to direct per-AppID fetch when index lookup is unavailable.
  }
  return null;
}

async function resolveFixForAppId(appId) {
  const now = Date.now();
  const cacheKey = KV_FIX_PREFIX + appId;
  const cached = await kvReadJson(cacheKey);
  if (cached) {
    const age = now - Number(cached.fetched_at || 0);
    if (cached.found && cached.entry && age < HIT_TTL_MS) {
      return cached.entry;
    }
    if (!cached.found && age < MISS_TTL_MS) {
      return null;
    }
  }

  const index = await loadAvailableAppIds();
  if (index !== null && !index.has(appId)) {
    await kvWriteJson(cacheKey, { fetched_at: now, found: false });
    return null;
  }

  const url = `${RAW_BASE}/${appId}.yaml`;
  const resp = await irori.callHost("host.http.fetch", {
    url,
    method: "GET",
    timeout_ms: 2500,
  });

  if (!resp || resp.status === 404) {
    await kvWriteJson(cacheKey, { fetched_at: now, found: false });
    return null;
  }
  if (resp.status < 200 || resp.status >= 300) {
    return null;
  }

  const entry = parseLaunchfixYaml(resp.body);
  if (!entry) {
    await kvWriteJson(cacheKey, { fetched_at: now, found: false });
    return null;
  }
  await kvWriteJson(cacheKey, { fetched_at: now, found: true, entry });
  return entry;
}

function buildFixCard(appId, entry) {
  const badges = [
    {
      type: "badge",
      label: entry.status ? clipText(entry.status, 32) : "Tested",
      tone: "success",
    },
  ];
  if (entry.proton) {
    badges.push({
      type: "badge",
      label: clipText(entry.proton, 40),
      tone: "accent",
    });
  }

  const children = [
    { type: "row", children: badges },
    {
      type: "metric",
      label: "Launch options",
      value: clipText(entry.launch_options, MAX_FIELD_CHARS),
    },
  ];

  if (entry.notes) {
    children.push({
      type: "text",
      text: clipText(entry.notes, MAX_FIELD_CHARS),
      muted: true,
    });
  }

  if (entry.tested_on) {
    children.push({
      type: "metric",
      label: "Tested on",
      value: clipText(entry.tested_on, 120),
    });
  }

  const actions = [
    {
      type: "button",
      label: "Copy launch options",
      action_id: "copy_launch_options",
    },
    {
      type: "link",
      label: "View on GitHub",
      href: `${GITHUB_BLOB_BASE}/${appId}.yaml`,
    },
  ];

  if (entry.source && isSafeHttpsUrl(entry.source)) {
    actions.push({
      type: "link",
      label: "Source",
      href: entry.source,
    });
  }

  children.push({ type: "row", children: actions });

  return {
    type: "card",
    title: "Launchfix",
    children,
  };
}

function extractSteamAppId(payload) {
  const raw = payload && typeof payload.steam_app_id === "string" ? payload.steam_app_id.trim() : "";
  return /^\d+$/.test(raw) ? raw : null;
}

irori.registerHook("ui.slot", async (payload) => {
  if (!payload || payload.slot !== "game_page_section") {
    return null;
  }
  const appId = extractSteamAppId(payload);
  if (!appId) {
    return null;
  }
  const entry = await resolveFixForAppId(appId);
  if (!entry) {
    return null;
  }
  return buildFixCard(appId, entry);
});

irori.registerHook("ui.action", async (payload) => {
  if (!payload || payload.slot !== "game_page_section") {
    return null;
  }
  if (payload.action_id !== "copy_launch_options") {
    return null;
  }
  const appId = extractSteamAppId(payload.game);
  if (!appId) {
    return null;
  }
  const entry = await resolveFixForAppId(appId);
  if (!entry) {
    return null;
  }
  return {
    copy_text: clipText(entry.launch_options, MAX_FIELD_CHARS),
    notice: "Copied launch options to clipboard",
  };
});
