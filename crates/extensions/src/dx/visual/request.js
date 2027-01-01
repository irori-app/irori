const wire = recipe.source;
// The launcher authorizes the origin and mediates the request. Never evaluate JSON.
async function read(id) {
  const url = wire.endpoint.replace("{id}", encodeURIComponent(id));
  try {
    const r = await irori.callHost("host.http.fetch",{url,method:"GET"});
    if (r.status !== 200 || typeof r.body !== "string" || r.body.length > 262144) return null;
    let value = JSON.parse(r.body);
    for (const key of wire.pointer.slice(1).split("/")) {
      if (!value || typeof value !== "object" || !Object.prototype.hasOwnProperty.call(value,key)) return null;
      value = value[key];
    }
    return value;
  } catch (_) { return null; }
}
function text(value,limit) {
  if (typeof value !== "string" && !Number.isFinite(value)) return "";
  return Array.from(String(value).replace(/[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/g," ").trim()).slice(0,limit).join("");
}
