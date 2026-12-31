---
title: Extensions and themes
seoTitle: 'Make your first Irori extension'
description: 'Install an extension, add a badge to game covers, check permissions and share your work. Includes an offline example and help with missing files.'
summary: Add a feature or change how your library looks.
order: 5
updated: 2026-12-30
related: [links-and-cli, troubleshooting, files-and-folders]
---

A **theme** changes how Irori looks. An **extension** adds a feature. For example, a theme can set aside space for a chart, and an extension can supply its numbers. Installing a theme never grants access to your games.

## Use an extension

Open **Settings → Addons**. Choose **Installed** to manage what you have, or **Online catalog** to explore if your build supports it. If you already have a trusted `.irori-ext.zip`, choose **Install file**.

Review the author and requested access. A cover search may need a website. A simple badge needs no website, account or access to your library. Decline an update if you don't understand a new request.

Use the switch in **Installed** to turn an extension off. Open its details to check permissions, change available options or copy a diagnostic report.

If your version shows **Irori picks**, choose an example and select **Review and install**. Pulse shows playtime. Backlog finds unplayed games. Insights opens Steam reviews and requirements. Bridge compares library snapshots. Community adds Irori release notes to News. Each is optional.

## Start without code

In builds with **Visual**, choose **Create an extension → Visual → Panel**. Name it **First play**. Keep **Installed** and **Never played** on. The preview should show two sample games. Choose **Save as** and use a new folder named `community.first`. Select **Test offline**. To try it on your own games, choose **Try for this session** and review the requested access.

Choose **Collections** if you only want a filter. Choose **Badges** for a label on every cover. Reopen the folder with **Open project** and save your changes as a separate copy.

## Your first badge

If you see **Create an extension**, choose **JavaScript** if offered, then pick a starter and a new folder. Edit `index.js` in a text editor. Select **Test offline** to try your code with sample data, then **Test and pack** to save a tested ZIP. Use these buttons only with code you trust.

Prefer the terminal? Start with [Build a badge](#badge). You'll edit one line of JavaScript. The **Community Lantern** label will appear on your game covers.

Check `irori --help` first. Irori 1.7.1 includes three starters. If your build lists `ext test`, you can also run the tutorial without opening your library. If it lists `ext doctor`, run `irori ext doctor --probe` to check the helper.

## Choose an example

| What you want | Where to start |
| --- | --- |
| A label on game covers | Use `--kind ui-slot` |
| More game details | Use `--kind general` |
| A read-only game store | Use `--kind store-adapter` |
| A list of installed puzzles | Use `--kind collection` if listed in help |
| A cover search with a sample result | Use `--kind artwork` if listed in help |

[Compass](https://github.com/irori-app/irori/tree/main/examples/extensions/compass) shows a sidebar page, a search field and a palette command. Check `irori ext capabilities --json` for `sidebar_controls`. [Launchfix](https://github.com/irori-app/irori/tree/main/examples/extensions/launchfix) shows how to ask for access to specific websites.

## Connect a theme

**Pulse** in Irori picks groups your games by playtime. The separate tutorial [Pulso](https://github.com/irori-app/irori/tree/main/examples/extensions/pulso) groups games you've played. It also sends seven **sample** values to the Dashboard theme. The tile hides itself when the extension is off. The built-in sessions chart uses your actual play history.

## Share your work

Use **Test and pack** to save a ZIP for installation. If your build offers **Review ZIP**, you can also prepare a packet for maintainers. Enter a public creator name, license, version requirement, changes and a reason for each permission. Select a screenshot with no personal details. Check the image and files before exporting. This only saves a local file.

To suggest a small example, follow the [community guide](https://github.com/irori-app/irori/tree/main/examples/extensions/community). Keep personal files, account details and test data outside the project folder. Include only files you can share. Check your ZIP in a fresh profile before sending it to anyone. A successful local check does not publish your extension. See the [release guide](https://github.com/irori-app/irori/blob/main/docs/EXTENSIONS.md#24-preparing-a-release-or-withdrawal) for review and withdrawal.

## Quick guides
