const button = {type:"button",action_id:"refresh",label:recipe.title};
const panel = (...results) => ({type:"card", children:[...results,button]});
irori.registerHook("ui.slot", () => panel());
irori.registerHook("ui.action", async ({action_id}) => {
  if (action_id !== "refresh") return null;
  const result = await read("");
  const label = recipe.title;
  let block;
  if (wire.target === "chart") {
    if (Array.isArray(result) && result.length && result.length<=28 &&
        result.every(n => Number.isInteger(n) && n>=0 && n<=65535))
      block = {type:"chart",label,values:result};
  } else if (wire.target === "progress") {
    if (Number.isFinite(result) && result>=0 && result<=100)
      block = {type:"progress",label,value:result/100};
  } else {
    const value = text(result,128);
    if (value) block = wire.target === "metric" ? {type:"metric",label,value} : {type:"text",text:value};
  }
  return {node:panel(block || {type:"text",text:"∅"})};
});
