// @ts-check
/// <reference path="../../.types/darqlinemp.d.ts" />

/** @param {string} id */
function element(id) {
  const found = document.getElementById(id);
  if (!found) throw new Error(`news.html has no #${id}`);
  return found;
}

const headline = element("headline");

darqlinemp.on("headline", (/** @type {{text: string}} */ news) => {
  headline.textContent = news.text;
});
