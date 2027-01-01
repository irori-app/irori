// No game data crosses the link. Only an explicit click sends a fixed greeting.
irori.registerHook("collection.filter", ({ games }) => [{
  id: "shortest", name: "Menos tempo de jogo primeiro", sort_only: true,
  game_keys: games.slice().sort((a, b) => a.playtime_mins - b.playtime_mins).map(g => g.key)
}]);

irori.registerHook("ui.slot", () => ({
  type: "card", title: "Sinal", children: [
    { type: "text", text: "Envie uma saudação fixa ao Farol. A lista de jogos fica aqui." },
    { type: "button", action_id: "test", label: "Enviar sinal de teste" }
  ]
}));

irori.registerHook("ui.action", async ({ action_id }) => {
  if (action_id !== "test") return null;
  const peer = "demo.reader";
  const link = await irori.callHost("host.peers.status", { peer });
  if (link.state !== "ready") return { notice: "Ative o Farol 1.x para receber o sinal." };
  await irori.callHost("host.peers.publish", { peer, topic: "hello", value: { pulse: 1 } });
  return { notice: "Sinal enviado. Abra o Farol e escolha Ler sinal de teste." };
});
