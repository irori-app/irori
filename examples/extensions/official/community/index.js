// Use the launcher's existing News refresh cycle.
irori.registerHook("feed.items", async ({ max_items }) => {
  const response = await irori.callHost("host.http.fetch", {
    url: "https://api.github.com/repos/irori-app/irori/releases?per_page=10", method: "GET"
  });
  if (response.status !== 200) return [];
  const releases = JSON.parse(response.body);
  if (!Array.isArray(releases)) return [];
  return releases.filter(r => !r.draft && /^https:\/\/github\.com\/irori-app\/irori\/releases\/tag\//.test(r.html_url))
    .slice(0, Math.min(max_items || 10, 10)).map(r => ({
      id: String(r.id), title: String(r.name || r.tag_name).slice(0, 100),
      url: r.html_url, summary: String(r.body || "").replace(/\s+/g," ").slice(0,180)
    }));
});
