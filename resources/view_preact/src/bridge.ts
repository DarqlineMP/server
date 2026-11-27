import type { RefObject } from "preact";
import { useEffect, useState } from "preact/hooks";

/** The latest snapshot of one topic, kept from the moment the module that created it loads. */
export interface Topic<T> {
  /** The last snapshot, or `undefined` before the first one. */
  get(): T | undefined;
  /** Calls `listener` on every new snapshot; returns the function that stops it. */
  subscribe(listener: () => void): () => void;
}

/**
 * Starts keeping the snapshots of `name`. Call it at the top level of a module: the client delivers the snapshots it
 * holds once, right after the page loads, and a handler registered later (in a component's effect) misses them.
 */
export function topic<T>(name: string): Topic<T> {
  let last: T | undefined;
  const listeners = new Set<() => void>();
  darqlinemp.on<T>(name, (data) => {
    last = data;
    listeners.forEach((listener) => listener());
  });
  return {
    get: () => last,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/** The latest snapshot of `source` as component state. */
export function useTopic<T>(source: Topic<T>): T | undefined {
  const [value, setValue] = useState(source.get);
  useEffect(() => {
    const update = () => setValue(source.get);
    update();
    return source.subscribe(update);
  }, [source]);
  return value;
}

/**
 * Keeps the element of `ref` as the one rectangle that takes the mouse when the view is open with
 * `input = "regions"`. A page with several panels declares all of them in one `setInputRegions` call instead.
 */
export function useInputRegion(ref: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    const declare = () => {
      const { x, y, width, height } = element.getBoundingClientRect();
      darqlinemp.setInputRegions([{ x, y, width, height }]);
    };
    const observer = new ResizeObserver(declare);
    observer.observe(element);
    window.addEventListener("resize", declare);
    declare();
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", declare);
      darqlinemp.setInputRegions([]);
    };
  }, [ref]);
}
