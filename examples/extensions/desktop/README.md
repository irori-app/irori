# Three small desktop projects

Use a build that lists `palette_search_prefix` and `values` in `irori ext capabilities --json`. All three examples use API 1. They work offline.

Open **Create an extension → Open project** and pick one of the folders here. Read the source, then choose **Test offline**. Use **Try for this session** to see it with your games after you approve the requested access. Quit Irori to end the session.

| Project | Try it | What to look for |
| --- | --- | --- |
| [Short sessions](minutes/index.js) | Choose **Under one hour** as the only collection filter. | Games with 1 to 59 minutes, longest first. A desktop card with a badge and `"provider": "example.minutes:short"` shows minutes for each match. |
| [Pocket Wiki](wiki/index.js) | Type `wiki orbital` in the command palette. Check who will receive it and select the command. | An offline tip about Orbital Station. You can also type in the sidebar page. |
| [First session](first-session/index.js) | Open its sidebar page. Choose **Review**, select a game and apply. | Only the selected games join the local category. Use **Undo** before closing the review. |

For a repeatable test, select **collection.filter** and use the [sample games](games.json). Expect two short sessions, Vale Verde followed by Northbound. Only Aurora qualifies for First session. For Pocket Wiki, select **ui.action** and choose the [sample question](question.json). These inputs live outside the project folders.

To share a project, choose **Test and pack**. Send the tested extension ZIP to a friend who wants to try it. A separate review packet is for catalog maintainers.

## Check all eight examples

From the repository root, set `IRORI_BIN` to the built desktop executable and run `python3 scripts/test_extension_examples.py`. Keep the matching extension helper beside the executable. Each test checks the source, builds a ZIP in a temporary directory and compares the two results offline.
