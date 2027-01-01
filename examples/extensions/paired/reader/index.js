// Accept a single known value. Never render arbitrary data from another package.
irori.registerHook("ui.slot", () => ({
  type: "card", title: "Farol", children: [
    { type: "text", text: "Consulte o sinal enviado nesta sessão." },
    { type: "button", action_id: "test", label: "Ler sinal de teste" }
  ]
}));

irori.registerHook("ui.action", async ({ action_id }) => {
  if (action_id !== "test") return null;
  const peer = "demo.sender";
  const link = await irori.callHost("host.peers.status", { peer });
  if (link.state !== "ready") return { notice: "Ative o Sinal 1.x para começar." };
  const last = await irori.callHost("host.peers.read", { peer, topic: "hello" });
  return { notice: last && last.pulse === 1 ? "Sinal recebido!" : "Sem sinal. Envie um pelo Sinal." };
});
