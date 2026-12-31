// Native file pickers, previews and snapshots stay inside Irori.
irori.registerHook("ui.slot", () => ({
  type: "card", title: "Library snapshots", children: [
    { type: "text", text: "Compare a library from another device or save your own progress. Only Irori can read the selected file." },
    { type: "transfer" }
  ]
}));
