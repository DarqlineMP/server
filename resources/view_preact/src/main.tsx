import { render } from "preact";
import { App } from "./app";
import "./style.css";

const css = (color: number) => "#" + color.toString(16).padStart(6, "0");

// The page takes the colors of the client's own interface, so it follows the server's theme.
darqlinemp.onTheme((theme) => {
  const style = document.documentElement.style;
  style.setProperty("--text", css(theme.color_text));
  style.setProperty("--accent", css(theme.color_accent));
  style.setProperty("--line", css(theme.color_line));
  style.setProperty("--panel", css(theme.color_panel));
  style.setProperty("--panel-opacity", String(theme.opacity));
});

render(<App />, document.getElementById("app")!);
