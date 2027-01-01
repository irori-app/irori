# Make your first Irori extension

Open **Stores → Addons → Online catalog**. Search for **installed games I have never played**. Choose Backlog, then **Download and test**. The helper uses sample data without installing anything. The five [Irori picks](official/README.md) are separate packages. Only run trusted examples.

## Start without code

1. Choose **Create an extension → Visual → Panel**. Name it **First play**.
2. Keep **Installed** and **Never played** checked. The preview shows Aurora and Solstice. Turn off **Installed** to add Bruma, then choose **Undo**.
3. Choose **Save as**. Give the new folder an ID like `community.first`. Use **Test offline** for fictional games or **Try for this session** to review access to your own library. Quit Irori to end the trial.
4. To keep it, choose **Review and install**. To share it, choose **Test and pack** and save the ZIP outside the project folder.

Choose **Collections** for a library filter or **Badges** for a fixed label on every cover. Leave **Share values** off unless you want other desktop panels or themes to show the data. You can reopen the folder and save a copy. Editing the generated JavaScript or manifest switches the project to code mode on reopen.

## Prefer JavaScript?

For an existing project, see [library data and manual categories](DATA.md) and [game notifications, queue access and paginated store imports](LIFECYCLE.md).

Choose **JavaScript** in the same window for five starter projects. Edit `index.js` in a text editor. Try the [three desktop examples](desktop/README.md) for per-game labels, palette search and local categories. Here is how to make a **Ready** badge from the terminal.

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

For more detail, see [the Studio guide](STUDIO.md). It covers test scenarios, local permissions, troubleshooting and sharing.

## Try another idea

Try [five optional extensions](official/README.md) or [share a small example](community/README.md).

| Example | What it does | What it needs |
| --- | --- | --- |
| [Compass](compass/index.js) | Searches and reorders three sample names. Type `Compass` in the command palette to reset them. | A sidebar page and a build with sidebar controls |
| [Pulso](pulso/index.js) | Counts games you've played. The seven chart values are examples. | Read access to your library |
| [Launchfix](launchfix/index.js) | Shows launch options on a game's page. | Library access, local storage and two websites listed in [its permissions](launchfix/extension.json) |

Run `irori --help` to see what your version includes. On newer builds, `irori ext capabilities --json` also lists supported controls and commands. See the [API reference](../../docs/EXTENSIONS.md#3-out-of-process-functional-extensions-irori-ext-host) or [connect an extension to a theme](../../crates/packs/examples/studio-guide/extensions.md).
