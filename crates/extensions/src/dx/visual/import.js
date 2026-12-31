irori.registerHook("metadata.resolve", async ({app_name}) => {
  if (wire.endpoint.includes("{id}") && (!app_name || app_name === "." || app_name === "..")) return null;
  const result = await read(app_name);
  if (wire.target === "rating")
    return Number.isFinite(result) && result >= 0 && result <= 100 ? {rating:result} : null;
  if (typeof result !== "string") return null;
  const value = text(result,wire.target === "summary" ? 4096 : 128);
  return value ? {[wire.target]:value} : null;
});
