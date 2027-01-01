// No web requests or library access. Search only these three sample names.
const games = ["Blue Reef", "Amber Dunes", "Echo"];
let reversed = false;
let search = "";
function page() {
  const names = games.filter(name => name.toLowerCase().includes(search));
  if (reversed) names.reverse();
  return {
    type: "card", title: "Compass", children: [
      { type: "text", text: "Search the sample games or reset from the command palette." },
      { type: "grid", columns: 2, children: [
        { type: "input", label: "Search sample games", action_id: "find" },
        { type: "toggle", checked: reversed, label: "Reverse order", action_id: "reverse" }
      ]},
      { type: "list", children: names.length
        ? names.map(text => ({ type: "text", text }))
        : [{ type: "text", text: "No matches. Reset to see all games." }] },
      { type: "command", action_id: "reset", label: "Reset sample games" }
    ]
  };
}
irori.registerHook("ui.slot", page);
irori.registerHook("ui.action", ({ action_id, value }) => {
  if (action_id === "find") search = String(value || "").trim().toLowerCase();
  else if (action_id === "reverse") reversed = Boolean(value);
  else if (action_id === "reset") { search = ""; reversed = false; }
  else return null;
  return { node: page(), notice: action_id === "reset" ? "Sample games reset" : undefined };
});
