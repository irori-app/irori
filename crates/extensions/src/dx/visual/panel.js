function panel() {
  const blocks = {
    hero: {type:"cover",collection:"selection",index:0,hero:true},
    summary: {type:"summary",source,collection:"selection"},
    covers: {type:"grid",columns:3,children:[0,1,2].map(index => ({type:"cover",collection:"selection",index}))}
  };
  return {type:"card",title:recipe.title,children:design.blocks.map(key => blocks[key])};
}
