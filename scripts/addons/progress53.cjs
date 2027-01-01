// Local fixture harness for trusted first-party examples only.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { runInNewContext } = require("node:vm");

const game = { runner: "steam", app_name: "1" };
const gameSlot = "game_page_section";
const sidebar = "sidebar_page";
const plain = value => JSON.parse(JSON.stringify(value));

function fixture(name, reply, settings = {}) {
  const source = join(__dirname, "../../examples/extensions/official", name, "index.js");
  const hooks = {};
  const calls = [];
  const irori = {
    settings,
    registerHook(event, fn) { hooks[event] = fn; },
    async callHost(method, args) {
      calls.push([method, plain(args)]);
      return reply(method, args);
    }
  };
  runInNewContext(readFileSync(source, "utf8"), { irori }, { timeout: 1000 });
  return {
    calls,
    slot: () => hooks["ui.slot"]({ slot: gameSlot, ...game }),
    action: (action_id, slot = gameSlot) =>
      hooks["ui.action"]({ action_id, slot, game: slot === gameSlot ? game : undefined }),
    collections: games => plain(hooks["collection.filter"]({ games }))
  };
}

async function historyPages() {
  const at = "2025-02-13T23:55:10-03:00";
  const journal = fixture("journal", () => ({
    total: 6, items: [{ started: at, seconds: 3661, crashed: true }]
  }), { language: "pt_BR" });
  assert.equal(journal.slot().title, "Diário de sessões");
  assert.equal(journal.calls.length, 0);
  assert.equal(await journal.action("page-200001"), null);
  const { node } = await journal.action("page-1");
  assert.deepEqual(journal.calls, [["host.sessions.list", { key: "steam:1", offset: 5, limit: 5 }]]);
  assert.equal(node.children[1].label, "2025-02-14 02:55 UTC · Falha");
  assert.equal(node.children[1].value, "1 h 1 min 1 s");
  assert.equal(node.children[3].children[0].action_id, "refresh");

  const laurels = fixture("laurels", () => ({
    total: 12, items: [{ at, name: "Summit" }, { at: "invalid", name: "" }]
  }));
  assert.equal(await laurels.action("offset-2"), null);
  const rows = (await laurels.action("offset-5")).node.children;
  assert.equal(laurels.calls.length, 1);
  assert.equal(rows[1].value, "2025-02-14 UTC");
  assert.equal(rows[2].label, "Untitled");
  assert.equal(rows[2].value, "?");
  assert.equal(rows[3].children[1].action_id, "offset-10");
}

async function rhythm() {
  const rows = [{ seconds: 660 }, { seconds: 900 }, { seconds: 600 },
    { seconds: 360 }, { seconds: 10, manual: true }, { seconds: 60, crashed: true }];
  const sample = fixture("rhythm", () => ({ items: rows }), { minutes: 10 });
  const parts = (await sample.action("refresh")).node.children;
  assert.equal(parts[0].items[1].value, "1");
  assert.equal(parts[1].value, "10.5 min");
  assert.deepEqual(plain(parts[2].values), [6, 10, 15, 11]);
  assert.equal(parts[3].value, 0.5);
  assert.equal(sample.calls[0][1].limit, 30);
}

async function highlights() {
  const samples = {
    "host.sessions.list": [
      { started: "2025-02-14T00:00:00Z", seconds: 10 },
      { started: "2025-02-14T00:00:10Z", seconds: 20 },
      { started: "2025-02-14T00:01:00Z", seconds: 100, manual: true }
    ],
    "host.achievements.list": [
      { name: "First", at: "2025-02-14T00:00:01Z" },
      { name: "Boundary", at: "2025-02-14T00:00:10Z" },
      { name: "Second", at: "2025-02-14T00:00:30Z" },
      { name: "Unmatched", at: "2025-02-14T00:01:05Z" }
    ]
  };
  const panel = fixture("highlights", method => ({ items: samples[method] }));
  const rows = (await panel.action("refresh")).node.children;
  assert.equal(rows[1].value, "2");
  assert.equal(rows[2].text, "Boundary · Second");
  assert.equal(rows[3].value, "1");
  assert.equal(rows[4].text, "First");
  assert.deepEqual(panel.calls.map(([, args]) => args.limit), [30, 100]);
}

async function milestone() {
  const panel = fixture("milestone", () => ({ playtime_mins: 81 }), { hours: 1 });
  const games = [47, 48, 61, 59, 60].map(n => ({ key: "g" + n, playtime_mins: n }));
  const [close, reached] = panel.collections(games);
  assert.deepEqual(close.game_keys, ["g59", "g48"]);
  assert.deepEqual(reached.game_keys, ["g61", "g60"]);
  const { node } = await panel.action("progress");
  assert.equal(node.children[0].value, 1);
  assert.equal(node.children[1].tone, "success");
}

async function queue() {
  const data = { paused: false, truncated: false, items: [{ state: "running" }] };
  const panel = fixture("queue", method => {
    if (method === "host.downloads.list") return data;
    data.paused = method === "host.downloads.pause";
    return { changed: true, paused: data.paused };
  });
  await panel.action("refresh", sidebar);
  assert.equal(await panel.action("pause", gameSlot), null);
  assert.equal(await panel.action("cancel", sidebar), null);
  const paused = await panel.action("pause", sidebar);
  assert.equal(paused.node.children[1].action_id, "resume");
  await panel.action("pause", sidebar);
  await panel.action("resume", sidebar);
  data.truncated = true;
  await panel.action("pause", sidebar);
  data.items = [];
  data.truncated = false;
  await panel.action("pause", sidebar);
  assert.deepEqual(panel.calls.map(([method]) => method).filter(m => !m.endsWith(".list")),
    ["host.downloads.pause", "host.downloads.resume"]);
}

async function bandwidth() {
  const items = [{ kind: "install", download_size: 62500000 },
    { kind: "update", download_size: 62500000 }, { kind: "install", download_size: null }];
  const panel = fixture("bandwidth", () => ({ items, truncated: true }), { mbps: 50 });
  const rows = (await panel.slot()).children;
  assert.equal(rows[2].value, "20 s");
  assert.equal(rows[4].value, "1");
  assert.match(rows[5].text, /100/);
  items.splice(0, 2);
  const unknown = (await panel.action("refresh", sidebar)).node.children;
  assert.equal(unknown[0].label, "Unknown sizes");
  assert.equal(unknown.some(row => row.label === "50 Mbps"), false);
}

(async () => {
  for (const test of [historyPages, rhythm, highlights, milestone, queue, bandwidth]) await test();
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
