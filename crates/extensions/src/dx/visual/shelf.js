// Use a small bounded window. Never persist a snapshot of the user's games.
async function shelf() {
  const {items} = await irori.callHost("host.library.list",{offset:0,limit:100});
  const entries = choose(items).slice(0,32).map(({runner,app_name}) => ({runner,app_name}));
  return {type:"shelf",title:recipe.title,entries};
}
