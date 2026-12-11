// @ts-check
/// <reference path="../../.types/darqlinemp.d.ts" />

/** @param {string} id */
function element(id) {
  const found = document.getElementById(id);
  if (!found) throw new Error(`scoreboard.html has no #${id}`);
  return found;
}

const title = element("title");
const leader = element("leader");
const laps = element("laps");
const clock = element("clock");

// The snapshots of dlmp.send_screen: the board by `board`, the race clock by `clock`.
darqlinemp.on("board", (/** @type {{title: string, leader: string, laps: number}} */ board) => {
  title.textContent = board.title;
  leader.textContent = board.leader;
  laps.textContent = `${board.laps} laps`;
});
darqlinemp.on("clock", (/** @type {{time: string}} */ race) => {
  clock.textContent = race.time;
});
// The client's theme colors the accent of the board.
darqlinemp.onTheme((theme) => {
  document.body.style.setProperty("--accent", `#${theme.color_accent.toString(16).padStart(6, "0")}`);
});
