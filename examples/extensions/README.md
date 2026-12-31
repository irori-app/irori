# Make your first Irori extension

Let's put a **Ready** badge on a game cover. You need Irori and a text editor. Everything in this example works offline.

**Prefer buttons?** Open **Stores → Addons → Create an extension** if available. Pick a starter, choose a new folder and edit `index.js`. Use **Test offline** to try your code with sample data. **Test and pack** tests the ZIP and saves it under a new name outside the project. Both buttons run code. Only use them with projects you trust.

## 1. Create a badge

Open a terminal in a folder where you keep projects. Run these commands one at a time.

```sh
irori ext new community.lantern --kind ui-slot
irori ext check community.lantern --hub
```

Open `community.lantern/index.js` in your editor. Change `Community Lantern` to `Ready` and save. Leave the rest alone. Irori reads `extension.json` to see what the extension needs. This one asks only to show a badge.

## 2. See it on a cover

Quit Irori, including the tray icon. From the same folder, run the following command.

```sh
irori --ext-dev community.lantern
```

Approve the preview, then open **Library**. Look for **Ready** on a cover. Quit Irori to end the preview.

Prefer to try it with a made-up game? If `irori --help` lists `ext test`, run `irori ext test community.lantern --event ui.slot` and look for `Ready` in the result.

## 3. Share it

```sh
irori ext build community.lantern
irori ext check community.lantern.irori-ext.zip --hub
irori ext test community.lantern.irori-ext.zip --event ui.slot
```

Only run the last command on your own or trusted code in a build with `ext test`. Share only the checked ZIP. Keep personal files and credentials out of the project folder. To install a trusted ZIP, open **Settings → Addons → Installed → Install file**. Review what it asks for. You can turn it off on the same screen.

## If nothing appears

Check that Irori has fully quit before starting the preview. If the app says the extension helper is missing, update or reinstall the full package from your usual source. Choose **Retry** in Addons. If your build offers `irori ext doctor --probe`, use it to check the installation without loading an extension.

![The missing helper warning in Addons with Retry and Copy diagnostics](../../docs/images/extensions/repair.webp)

## Try another idea

Try [five optional extensions](official/README.md) or [share a small example](community/README.md).

| Example | What it does | What it needs |
| --- | --- | --- |
| [Compass](compass/index.js) | Searches and reorders three sample names. Type `Compass` in the command palette to reset them. | A sidebar page and a build with sidebar controls |
| [Pulso](pulso/index.js) | Counts games you've played. The seven chart values are examples. | Read access to your library |
| [Launchfix](launchfix/index.js) | Shows launch options on a game's page. | Library access, local storage and two websites listed in [its permissions](launchfix/extension.json) |

Run `irori --help` to see what your version includes. On newer builds, `irori ext capabilities --json` also lists supported controls and commands. See the [API reference](../../docs/EXTENSIONS.md#3-out-of-process-functional-extensions-irori-ext-host) or [connect an extension to a theme](../../crates/packs/examples/studio-guide/extensions.md).
