// The chat's lines as the client hands them, and an input the chat key opens. Lines fade out after a while unless the
// input is open.
const chat = document.getElementById("chat");
const list = document.getElementById("lines");
const input = document.getElementById("input");
const MAX_LINES = 100;
const STAY_MS = 15000;

const hex = (color) => "#" + color.toString(16).padStart(6, "0");

darqlinemp.onTheme((theme) => {
  chat.style.setProperty("--accent", hex(theme.color_accent));
  chat.style.setProperty("--text", hex(theme.color_text));
  chat.style.setProperty("--name", hex(theme.color_name));
});

// A run without a color of its own takes its class's: the theme's text color, or its name color for an author.
const span = (text, color, className) => {
  const s = document.createElement("span");
  s.textContent = text;
  if (className) s.className = className;
  if (color !== null) s.style.color = hex(color);
  return s;
};

darqlinemp.onChat((line) => {
  const item = document.createElement("li");
  if (line.player !== null) {
    item.append(span(line.name, line.color, "name"), span(": " + line.text, null));
  } else {
    for (const run of line.runs) item.append(span(run.text, run.color));
  }
  list.append(item);
  while (list.children.length > MAX_LINES) list.firstElementChild.remove();
  setTimeout(() => item.classList.add("old"), STAY_MS);
});

darqlinemp.onChatInput((open) => {
  chat.classList.toggle("open", open);
  input.hidden = !open;
  if (open) {
    input.value = "";
    input.focus();
  } else {
    input.blur();
  }
});

input.addEventListener("keydown", (event) => {
  if (event.key !== "Enter") return;
  if (input.value.trim() !== "") darqlinemp.chat(input.value);
  darqlinemp.closeChat();
});
