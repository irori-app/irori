const tips = ["Orbital Station opens after sunset.", "Aurora has two hidden paths.", "Solstice starts at the lighthouse."];
function page(text) {
  return {type: "card", title: "Pocket Wiki", children: [
    {type: "input", action_id: "search_wiki", label: "Try orbital"},
    {type: "text", text}
  ]};
}
irori.registerHook("ui.slot", () => page("Type wiki orbital in the palette."));
irori.registerHook("ui.action", ({action_id, value}) => {
  if (action_id !== "search_wiki") return null;
  const word = String(value || "").trim().toLowerCase();
  const hit = word && tips.find(tip => tip.toLowerCase().includes(word));
  const text = hit || "Try wiki orbital";
  return {node: page(text), notice: text};
});
