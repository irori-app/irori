# Follow games and import a store catalog

## Receive game notifications

This example saves a short summary of the most recent session. All three permissions need user approval. The extension has its own local key-value storage. Leave out `kv` if you only need to react to the current event.

Save this as `extension.json` in a new extension folder.

```json
{
  "manifest_version": 1,
  "api_version": "1",
  "id": "community.lastsession",
  "name": "Last session",
  "version": "1.0.0",
  "entry": "index.js",
  "events": ["game.exited"],
  "permissions": { "library_read": true, "game_events": true, "kv": true }
}
```

Save this as `index.js` alongside it.

```js
irori.registerHook("game.exited", async ({ key, seconds, crashed }) => {
  await irori.callHost("host.kv.set", {
    key: "last_session",
    value: JSON.stringify({ key, seconds, crashed })
  });
  return null;
});
```

Name each event explicitly in the manifest. All events provide `key`, `runner` and `app_name`. Irori skips hidden games, removed titles, DLC and identifiers that could reveal a local path.

| Event | Delivery point |
| --- | --- |
| `game.started` | Irori marks the game as playing. For a watched launcher, this waits for game detection. |
| `game.exited` | A tracked session ends. The payload also contains `seconds` and `crashed`. |
| `game.installed` | A queued game installation finishes successfully. |
| `game.updated` | A queued game update finishes successfully. |

Irori indexes subscriptions without starting a worker. Delivery is asynchronous and best effort. It preserves queue order and can drop notifications during shutdown, timeout or overload. The queue holds up to 32 pending events. A hook has a 1.5-second execution budget. Its return value is ignored. Read session history separately when you need a complete report.

## Inspect the game download queue

Add `downloads_read` alongside `library_read`. In a hook, call `await irori.callHost("host.downloads.list", {})`. The response includes `paused`, `truncated` and up to 100 visible active items. Each item has a game `key`, `kind` (install or update), `state` and `download_size` in bytes or null. File paths, web downloads, account details and history stay private.

For an explicit user action, an installed extension with separate `downloads_control` approval and `library_read` can call `host.downloads.pause` or `host.downloads.resume` with `{}`. The response includes `paused` and `changed`. Both operations apply to the whole game queue. They reject empty queues, more than 100 items, private entries, held extensions and pending cancellations. Resume requires connectivity. An extension cannot enqueue, delete or cancel a download through this API.

## Import a paginated catalog

Existing stores can continue returning an array. For a larger catalog, declare `store_adapter` and include `store.games` in the store's events. Use this hook inside the store project.

```js
irori.registerHook("store.games", ({ cursor }) => {
  if (cursor === undefined) {
    return { games: [{ app_name: "1", title: "Aurora" }], next_cursor: "part-2" };
  }
  if (cursor !== "part-2") throw new Error("Unknown page");
  return { games: [{ app_name: "2", title: "Solstice" }] };
});
```

Each page receives the same `full` and `slot_id` values. The first request omits `cursor`. Subsequent requests carry the previous page's `next_cursor`. Use a distinct, nonempty cursor up to 1,024 bytes. Omit it or return null for the final page. Keep continuation data in the cursor since a worker can hibernate.

Return a unique `app_name` and a nonempty `title` for each game. Paginated refreshes accept up to 64 pages, 50,000 games and 32 MiB of compact JSON combined, subject to the 8 MiB RPC frame limit per response. A repeated cursor, invalid record, duplicate ID or failed page leaves the previous catalog in memory and on disk. Irori commits the refreshed catalog only after all pages have passed validation.
