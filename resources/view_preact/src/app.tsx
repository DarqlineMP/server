import { useRef } from "preact/hooks";
import { topic, useInputRegion, useTopic } from "./bridge";

/** What `server.lua` sends under the topic `state`. */
interface State {
  name: string;
  count: number;
}

const state = topic<State>("state");

export function App() {
  const panel = useRef<HTMLElement>(null);
  useInputRegion(panel);
  const current = useTopic(state);
  return (
    <section class="panel" ref={panel}>
      <h1>View template</h1>
      <p>{current ? current.name : "Waiting for the server..."}</p>
      <p class="count">{current ? current.count : "-"}</p>
      <div class="buttons">
        <button onClick={() => darqlinemp.action("add", { amount: 1 })}>+1</button>
        <button onClick={() => darqlinemp.action("add", { amount: 5 })}>+5</button>
        <button onClick={() => darqlinemp.action("close")}>Close</button>
      </div>
    </section>
  );
}
