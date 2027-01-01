# Read and update local game data

Call `irori.callHost` inside an extension hook. Add `"library_read": true` to
`permissions` in `extension.json` for every call below. Request each additional
permission only when you need it. Writes require an installed extension and
approval for its current version. Offline tests return fictional responses.
A development session cannot change the library.

For example, a panel with `collections_read` can show the first game's manual
categories. Handle an empty library before requesting a game.

```js
const { items } = await irori.callHost("host.library.list", { limit: 1 });
if (items.length) {
  const { key } = items[0];
  const categories = await irori.callHost("host.collections.list", { key });
  // Render categories.items as plain text in your panel.
}
```

Use the returned `key` unchanged. Hidden games, removed entries, DLC and
path-like IDs are excluded. List calls accept an optional zero-based `offset`
up to 1,000,000 and a `limit` of 1-100 (default 50). Each page returns
`{ items, total }`. Request pages sequentially.

| Host call | Additional permission | Scope |
| --- | --- | --- |
| `host.library.list`, `host.library.get` | None | Get takes `{ key }`. Results include title, runner, app ID, installation state, minutes played, favourite and rating. |
| `host.library.update` | `library_write` | Supply `key` and a boolean `favourite`, a `rating` of 1-5, or both. Zero clears the rating. |
| `host.collections.list` | `collections_read` | Supply `key` to read manual category names for this game. |
| `host.collections.update` | `collections_write` | Send `{ key, category, member: true }` to add the game, or `false` to remove it. A new name creates a category. Empty categories survive. Smart categories remain untouched. |
| `host.sessions.list` | `sessions_read` | Supply `key` to read finished sessions, newest first. |
| `host.sessions.add` | `sessions_write` | Send `{ key, id, started, seconds }` for one finished session of 1-86,400 seconds. Adds manual playtime once. |
| `host.achievements.list` | `achievements_read` | Supply `key` to read local unlock history. |
| `host.achievements.import` | `achievements_write` | Send `{ key, unlocks: [{ id, name, at }] }`. Imports 1-100 entries per call into local history. Store completion and points stay unchanged. |

Use a trimmed category name of 1-64 characters without paths or control
characters. Extensions may add up to 64 memberships per game and create
categories while fewer than 256 manual categories exist.

Import history only after the game exits. Use RFC 3339 timestamps from 1970
through the present and stable IDs of 1-96 ASCII letters, digits, dots,
underscores or hyphens. Irori scopes IDs to the extension and game, so retries
with the same data are safe. Unlock names allow 1-128 characters. The limit is
2,048 imported unlocks per game across extensions.

See [game events and downloads](LIFECYCLE.md) for queue access and notifications.
