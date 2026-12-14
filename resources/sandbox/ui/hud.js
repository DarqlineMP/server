// A HUD page: it shows what the server and the client hand it, and takes the input only while the server gives it the
// focus (/hudmenu).
const hud = document.getElementById("hud");
const menu = document.getElementById("menu");

darqlinemp.on("online", (online) => {
  document.getElementById("online").textContent = String(online.count);
});

darqlinemp.on("mine", (mine) => {
  hud.hidden = !mine.shown;
  document.getElementById("mine").textContent = String(mine.count);
});

darqlinemp.onHud((readout) => {
  document.getElementById("money").textContent = readout ? "$" + readout.money : "-";
});

darqlinemp.onTheme((theme) => {
  hud.style.borderLeftColor = "#" + theme.color_accent.toString(16).padStart(6, "0");
});

// A part that changes every second: only it is copied to the game each time.
let ticks = 0;
setInterval(() => {
  ticks += 1;
  document.getElementById("ticks").textContent = String(ticks);
}, 1000);

// The menu shows while the page has the focus; each item proposes an action, and the server decides.
darqlinemp.onFocus((focused) => {
  if (!focused) menu.hidden = true;
});

darqlinemp.on("menu", (state) => {
  menu.hidden = false;
  document.getElementById("menu-count").textContent = String(state.count);
});

for (const button of menu.querySelectorAll("button")) {
  button.addEventListener("click", () => darqlinemp.action(button.dataset.action, {}));
}
