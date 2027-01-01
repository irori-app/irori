// Only a click sends a numeric Steam ID. No library upload on page open.
function panel(game, extra = []) {
  const id = String(game.steam_app_id || (game.runner === "steam" ? game.app_name : ""));
  if (!/^[0-9]{1,12}$/.test(id)) return null;
  return { type: "card", title: "Steam reviews", children: [
    ...extra,
    { type: "button", label: "Load reviews", action_id: "reviews" },
    { type: "link", label: "System requirements", href: "https://store.steampowered.com/app/" + id + "/#game_area_sys_req" }
  ] };
}
irori.registerHook("ui.slot", game => panel(game));
irori.registerHook("ui.action", async ({ action_id, game }) => {
  if (action_id !== "reviews" || !game || !panel(game)) return null;
  const id = game.steam_app_id || game.app_name;
  try {
    const response = await irori.callHost("host.http.fetch", {
      url: "https://store.steampowered.com/appreviews/" + id + "?json=1&language=all&num_per_page=0", method: "GET"
    });
    const stats = JSON.parse(response.body).query_summary;
    if (response.status !== 200 || !(stats.total_reviews > 0)) return { notice: "No reviews available." };
    const ratio = Math.min(1, Math.max(0, stats.total_positive / stats.total_reviews));
    return { node: panel(game, [
      { type: "metric", label: "Positive", value: Math.round(100 * ratio) + "%" },
      { type: "progress", label: "Positive reviews", value: ratio }
    ]) };
  } catch { return { notice: "Could not load Steam reviews." }; }
});
