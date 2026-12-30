# Build a desktop theme for Irori

[Português do Brasil](pt-BR.md) · [Code walkthrough](code.md) · [Studio manual](../THEME_STUDIO.md) · [Manifest schema](../../src/pack-v2.schema.json)

Pick a screen below and make one change. You can start with a visual draft, edit a JSON file, or use both. These examples need a build from this pull request with extension support. The published 1.7.1 predates the new library recipes. The examples target **Desktop**. The screenshots show the Linux app in Portuguese with fictional games.

**First run.** Save your current appearance profile. Open **Settings → Appearance → Packs → Theme Studio** or run `irori --theme-studio`. Use **Project** to open a draft and **Save draft** to keep an editable copy. Use **Try now** to compare, enable **Layout** for the screen you edited and optionally enable **Motion**. Choose **Install and mix**, review the changes and select **Apply**. Escape returns to editing during comparison.

## Argila · a light game page

[Open the editable draft](../desktop-studio/Irori-Argila.irori-draft) · [More visual drafts](../desktop-studio/README.md)

![Light game page with a small portrait cover, a warm mountain backdrop and a separate facts column](../../../../docs/screenshots/theme-studio/argila.webp)

Download the raw draft or open it from a checkout. In **Create**, select **Desktop → Game page**, then pick the cover in the preview. Use **Components** if another layer covers it. Change its width, try a different alignment and compare a short title with a long one. Switch between narrow and wide previews. The facts column should stack without hiding the main action. In the generated manifest, inspect `desktop.game_page` and the `desktop.game` scene.

## Prisma · a fan of games

[Edit the library scene](../prisma-library.json) · [Card components](../desktop-components/README.md)

![Dark library with a title card on the left, an angled carousel across the top and wide game cards below](../../../../docs/screenshots/theme-studio/prisma.webp)

Generate the packs with the [code walkthrough](code.md). Open Prisma, switch between All and Favorites and watch the arrangement change. In `cards.layouts`, the rules cover favorites, the Arcade category, Linux and a wider default view. Try changing the last rule's `orbit.initial` to another key already present in its `states`. Preserve the node IDs. Test on the desktop with real filters, since the Studio preview uses sample data.

## Ícones · a progress dashboard

[Edit the complete manifest](../community.irori-icones/manifest.json) · [Image selection and fallbacks](../DESKTOP_IMAGES.md)

![Progress bars and a selected game summary above a carousel and large square game icons](../../../../docs/screenshots/theme-studio/icones.webp)

Choose **Widgets → Images**. Use game icons for ordinary cards and keep banners in the carousel. In JSON, change `widgets.desk.images.source` and override individual locations in `slots`. Try a game without an icon and enable the cover fallback. The progress row uses play history and achievements from your profile. A clean library has no sample progress. This example shows image choices in the classic layout. The **Icons** recipe in the next example controls the grid itself.

## Painel · a modular library with animated art

[Edit the small manifest](../library-panel.json) · [Library controls and media limits](../LIBRARY_SHELF.md)

![Modular grid with a panoramic sunset, a planet icon, a Favorites folder, a reserved cell and a large star tile](../../../../docs/screenshots/theme-studio/panel.webp)

1. In **Widgets → Library**, compare **Icons** and **Panel**. Choose Panel, adjust the gap, corners and selection effect, then apply the recipe to your project. Try and apply the project.
2. Open **Library** in grid view and clear any search. Choose **Edit**. Select a game and cycle its size to 2×2. Drag it or press Space, move with the arrows and press Space again. Escape cancels a move.
3. Select a free **+** on the last page to reserve space, create a folder or add a local image. Move games onto the folder. On an existing game, **GIF · WebP** assigns personal artwork. On a decoration, **Link game** makes it a shortcut.
4. Save and leave editing. Enable animated artwork in Settings and focus the game. Reduced motion takes priority. The economy option limits the panel to one animation. Use **Classic** to restore the standard grid.

![Studio library tab showing the three layout choices, a sample board and controls for corners, selection and motion](../../../../docs/screenshots/theme-studio/editor.webp)

The shared recipe sets the look and behavior. Each player chooses their own games, folder contents, positions and GIFs. A screenshot is a static example. Installing Painel will populate the grid from your library.

## Share a theme someone else can use

| What you want to share | What to send |
| --- | --- |
| A project for another Studio author | An editable `.irori-draft` saved under a new name |
| A look for players | The validated `.irori-pack.zip` plus a screenshot and compatibility notes |
| Changes for code review | The source manifest and its referenced assets, with a small before and after example |
| Optional data from an extension | A separate extension with explicit permissions and a usable fallback when disabled |

In **Project → Review ZIP**, check every asset and attribution. Give forks a new ID, record the tested Irori commit, list the screens and opt-ins, and describe how to restore the old look. Test the archive in a second profile with no optional extensions. Keep private library data, credentials and personal media out of the archive. Review the [community checklist](../COMMUNITY.md) before sharing. Local validation does not publish a theme.

For a bug report include the smallest reproducing file, the selected scene, window size, UI scale, motion setting and expected result. Use fictional or redacted screenshots. See the [contribution guide](../../../../CONTRIBUTING.md) and [scene tests](../SCENE_TESTING.md).
