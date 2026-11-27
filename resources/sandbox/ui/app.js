// Shows the server's state and proposes actions; the resource decides what they do.
const panel = document.getElementById("panel");

darqlinemp.on("state", (state, revision) => {
  document.getElementById("who").textContent = state.name;
  document.getElementById("count").textContent = String(state.count);
  document.getElementById("revision").textContent = String(revision);
});

document.getElementById("add1").addEventListener("click", () => darqlinemp.action("add", { amount: 1 }));
document.getElementById("add5").addEventListener("click", () => darqlinemp.action("add", { amount: 5 }));
document.getElementById("close").addEventListener("click", () => darqlinemp.action("close", {}));

// The client tells the page whether the player's microphone is being sent.
darqlinemp.onVoice((state) => {
  document.getElementById("voice").textContent = state;
});

// In regions input the panel alone takes the mouse.
const declare = () => {
  const r = panel.getBoundingClientRect();
  darqlinemp.setInputRegions([{ x: r.left, y: r.top, width: r.width, height: r.height }]);
};
new ResizeObserver(declare).observe(panel);
declare();
