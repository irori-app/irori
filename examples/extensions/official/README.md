# Five optional desktop extensions

Open **Stores → Addons → Online catalog**. Choose a package, try **Download and test**, then select **Review and install**. Check the requested access before accepting. The Installed tab lets you disable an extension or return to it. Nothing here is enabled by default.

| Extension | Where to look | What it uses |
| --- | --- | --- |
| [Pulse](pulse/index.js) | Open Pulse in the sidebar. The four bars count games by hours played. | Visible games and their playtime |
| [Backlog](backlog/index.js) | Open Backlog or search for “Installed and unplayed” in the command palette. Select it again to clear the filter. | Installed status and playtime. Pulse adds an optional chart and shortcut. |
| [Insights](insights/index.js) | Open a Steam game, then load reviews or follow the requirements link. | The Steam website and the game's Steam ID |
| [Bridge](bridge/index.js) | Open Bridge and choose a file or prepare an export. Review the counts before confirming. | A local JSON file you select. The script never receives its contents. |
| [Community](community/index.js) | Refresh News to see public Irori releases. | The GitHub releases API |

**Make it yours.** Switch on **Replace library layout** on a sidebar page to use it as your library. Press **Ctrl+1** to restore the original. Choose an extension with a palette command under **Extensions**. Pick **Ctrl+Shift+J**, **K** or **L** beside the command. Select the same key again to clear it. Use Command on macOS. Installed command shortcuts can survive a restart. A changed grant, command or package can require choosing the shortcut again. A shared arrow means the key is in use. Check the old and new names before clicking again. Page pins and session previews expire when you quit.

**Keep exports private.** Bridge includes visible game titles and IDs, minutes played, session dates and lengths, and achievement totals. Read each pair from left to right. Your library comes first, followed by the file. An empty set (∅) means the game is missing locally. Imports stay in the comparison view. They cannot update a store, unlock achievements or replace your play history. Use a new file name for each export. Limits are 8 MiB, 10,000 games and 50,000 sessions.

| Assign a keyboard shortcut | Read a playtime chart |
| --- | --- |
| ![Pulse in Addons](../../../docs/images/extensions/central.webp) | ![Five fictional games grouped by playtime](../../../docs/images/extensions/pulse.webp) |

## Try the source

From the repository root, run these commands for a trusted example.

```sh
irori ext check examples/extensions/official/pulse --hub
irori ext build examples/extensions/official/pulse --output pulse.irori-ext.zip
irori ext test pulse.irori-ext.zip --json
```

**Test offline** uses sample replies for Insights and Community. Look for **80%** and **Demo**. Select **ui.action** to try a Steam or GOG game in Insights. Only the Steam example returns reviews. You can test empty replies, unavailable services and denied access. A simulated failure can produce an error, which helps you check how the extension handles it.

To replace the bundled replies, add `--responses examples/extensions/responses.json` to the test command. This supplies sample replies offline. No sign-in is needed. See the [control reference](../../../docs/EXTENSIONS.md#declarative-ui-slots-irori-ui-kit-component-tree) and [how to share an example](../community/README.md).
