# Desktop Extension Studio

[First project](README.md) · [Five ready-made examples](official/README.md) · [Code samples](desktop/README.md) · [API reference](../../docs/EXTENSIONS.md)

## What works in this build?

Use **Stores → Addons** or **Settings → Addons**. Open the catalog and search for **unplayed** or **jogos instalados que nunca abri**. Review a package before installing it. **Download and test** runs the verified ZIP against synthetic data. Without a connection, installed extensions, local projects and the most recent verified catalog remain available for inspection. In the examples shelf, **Test offline** opens a temporary project for each of the five starters, even after a catalog refresh or installation. **Download and test** uses the verified release when available. Review permissions separately before installing. These copies use separate `community.example.*` IDs and never replace signed packages.

The instructions below apply to the desktop preview with **Visual** and **JavaScript** tabs. For a packaged build, run `irori ext capabilities --json` and look for `visual_templates`. Older API 1 builds may have only the command line. Keep the supplied helper next to the executable. If the helper is missing, use **Retry** after repairing the installation.

## Choose a starting point

| I want to… | Start here | Access |
| --- | --- | --- |
| Put a fixed label on covers | Visual → Badges | Draw a badge |
| Find installed games I have never played | Visual → Collections | Read visible game metadata |
| Count matches and show up to three covers | Visual → Panel | Read visible game metadata and draw a sidebar page |
| Use a public statistic in a card | Visual → Web panel | Read one HTTPS origin on demand and draw a sidebar page |
| Map a remote game field | Visual → Importer | Read one HTTPS origin and resolve metadata for a game |
| Look up artwork, add a store or bring my own rules | JavaScript | Review the starter and keep only the access you need |

In Visual, enter a title of up to 32 characters. The preview uses five fictional games. **Save as** makes a new folder. Give each project its own ID, such as `community.first`. Turning off a filter updates the preview. **Undo** reverses the most recent rule change. Save a new copy to test the changed project. **Open project** recognizes an unchanged generated manifest and source. After manual edits, it opens the folder as code. Keep your original folder for future edits.

**Try for this session** requests access to real games and ends when you quit. **Review and install** asks for lasting approval. On a sidebar page, use **Pin** to add a button to Activity or a game page. Pinning to Add a game changes the desktop palette shortcut for this session. You can still open the native dialog from the footer or the library toolbar. The pinned button receives no game details. If two pages want the same place, check the names before confirming.

## Build a panel without code

Start with a preset. Pick **all** or **any** for the active conditions and compare the matches in both previews. In a panel, drag the summary, covers or highlight into order or use the move buttons. Try a chart by hours or installation status. Turn on the shelf to request a Big Screen surface. The shelf shows matches as covers. Controls, charts and badges retain their original desktop placement. A disabled shelf preview does not request Big Screen access. These previews illustrate the generated widgets with fictional data and do not switch your launcher layout.

For a **Web panel**, use a public HTTPS GET endpoint without credentials, query strings or fragments. Enter a JSON pointer like `/data/score` for a number, or choose a text field, percentage or chart series. The **Importer** uses the same steps for summary, publisher, developer or rating. Use `{id}` in the path to insert the game identifier. The offline input uses ID 42. Test with a small response body (up to 16 KiB). The visual editor never contacts the endpoint. Save the generated recipe in its own folder. Reopen it and save a copy to reuse its layout. Responses used for testing stay outside the package.

## Check a result

**Test offline** runs trusted code in a separate worker with fictional inputs. It has no real HTTP, credentials or saved library. Select a hook to supply your own input file. Use **responses.json** to provide a map of exact URLs to JSON bodies. **Reset the file** by clicking its name. Use UTF-8 JSON objects up to 256 KiB each. An event or permission missing from the manifest blocks the test.

| Try | What to check |
| --- | --- |
| Community, default | The sample release is called Demo. |
| Insights, default | The reviews action returns 80%. |
| Insights, ui.action, GOG | The action runs and returns no review. |
| Empty | The collection receives no sample games. A simulated HTTP request gets an empty list. |
| Unavailable or Access denied | Simulated HTTP returns 503 or fails. Check how the script handles the error. |

A check beside elapsed time means execution finished. The action marker describes whether a value came back. A dot means the action or expected result was not checked. Exact expected results are built in for the default Insights and Community cases. Review custom output yourself. **Copy anonymous summary** excludes code, error text, paths, game titles and response bodies.

The inspector reports elapsed time, script size, host calls and individual hook durations and result sizes. On Linux it also samples the helper RSS after hooks when the operating system makes it available. An unavailable value does not mean zero. These are samples of the whole process, not a peak or a profile of GPU memory. Nothing polls the process outside explicit tests.

**Test and pack** reruns the selected case on the ZIP and refuses to replace an existing file. Put your fixtures outside the project. Common test directories, local input and response files, nested ZIPs and common credential filenames are excluded. This cannot detect a secret pasted into code or an arbitrary file. Inspect the archive before sharing it.

## For authors

- Use the [API types](../../crates/extensions/src/irori.d.ts) and the files generated beside your starter. Check `irori.capabilities?.().collectionValues` before relying on newer features. A feature flag never grants access.
- With `public: true`, a collection can provide a global value and up to 1,024 per-game values. Use a number, boolean or short string of up to 48 characters. Values for hidden games and nonmembers are discarded. Use a card badge provider such as `example.minutes:short`. Supply sorted game keys and enable ranked mode to order the library when this filter is selected alone.
- A palette command whose action ID starts with `search_` accepts the rest of the query when confirmed. The [wiki sample](desktop/wiki) maps **wiki orbital** to the text **orbital**. Up to six matching commands appear. The text limit is 256 characters. A newer search cancels pending feedback from the old one.
- A sidebar summary for your own collection offers **Review**. The user can choose games to add to the named category. Only collections with the ID `publisher` or `developer` can suggest the matching local override using public per-game text. Only the first 100 visible matches are offered. The comparison uses local overrides. An empty marker means no override. The user chooses each row. Undo is available in the same review and skips changed values. No store data is written.
- Use **Bridge** to compare time and achievement counts. It never writes achievements or imports history into the library.

## Ready to share?

Give testers the extension ZIP. For maintainers, use **Review ZIP** after packing a project. Enter public credits, a redistribution license, a compatible Irori version, changes and why each permission is needed. Select a clean screenshot. Check every file, the picture and the requested access. Confirm redistribution rights and choose **Export**. Keep email addresses, profile names, private paths, tokens and personal game art out of the packet.

Separate optional dependency declarations with a semicolon, for example `community.stats@^1.0.0; community.art@>=2, <3`. They describe the release for the reviewer. They do not install software or authorize messages.

The last step shows the local packet digest. **Read feedback** accepts an unsigned decision produced by [the review tool](../../scripts/addons/review.py) for that exact archive. The app checks the identifiers and digests. It cannot verify the identity of a reviewer from this file. Only a maintainer can publish the package. See [signed releases](../../docs/EXTENSIONS.md#independent-extension-releases).
