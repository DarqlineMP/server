/**
 * The page API of a DarqlineMP resource view.
 *
 * The client gives every view page the global `darqlinemp` object before any script of the page runs. A page shows
 * what its resource sends and proposes actions; the resource on the server decides what they do. The Lua side of the
 * same view is `dlmp.open_view` and `View` in `dlmp.lua`; the guide is `docs/guides/views.md`.
 *
 * A page shown as a screen on surfaces in the world (`[screens]` in `resource.toml`) gets the snapshots of
 * `dlmp.send_screen` through `on`, with revision 0, and the theme through `onTheme`. It gets no input, HUD or voice
 * state; its `action` and `setInputRegions` go nowhere, and `secure` is rejected with `forbidden`.
 *
 * Reference this file from a `tsconfig.json` (`"include": ["src", "../.types/darqlinemp.d.ts"]`) or from a plain
 * script with `/// <reference path="../.types/darqlinemp.d.ts" />` and `// @ts-check`.
 */
declare namespace Darqlinemp {
  /** A value of an action field. */
  type FieldValue = boolean | number | string;

  /** A rectangle in CSS pixels of the page, as `Element.getBoundingClientRect()` returns it. */
  interface Rect {
    x: number;
    y: number;
    width: number;
    height: number;
  }

  /** The look of the client's own interface. Colors are `0xRRGGBB` numbers. */
  interface Theme {
    font: "sans" | "mono";
    /** 10 to 48, in pixels at a screen height of 1080; scale it with the height. */
    font_size: number;
    /** 0 to 1: the density of dark bars and panels. */
    opacity: number;
    /** 0 to 1: the strength of the line's glow. */
    glow: number;
    color_text: number;
    color_name: number;
    color_time: number;
    color_line: number;
    color_accent: number;
    color_panel: number;
    color_icon: number;
    color_health: number;
    color_armor: number;
    color_breath: number;
    color_money: number;
  }

  /** Whether the local player's microphone is being sent. */
  type Voice = "idle" | "transmitting" | "muted";

  /**
   * What the local player's HUD shows. The values come from the client's own game state and are for display only: the
   * resource has its own copy of each on the server.
   */
  interface Hud {
    /** Points; 100 points fill the bar. */
    health: number;
    armor: number;
    /** 0 to 1. */
    health_share: number;
    armor_share: number;
    /** 0 to 1, `null` out of water. */
    breath_share: number | null;
    money: number;
    /** The weapon id. */
    weapon: number;
    clip: number;
    ammo: number;
    wanted: number;
    hours: number;
    minutes: number;
    area: string;
    vehicle: string;
  }

  /** The answer to a `secure` request. */
  interface SecureReply {
    ok: boolean;
    fields: string[];
  }

  interface Bridge {
    /**
     * Calls `handler` with every snapshot the resource sends under `topic` (`view:send(topic, data)`), and with the
     * view's revision at that snapshot.
     *
     * Snapshots are not replayed: register every handler while the page's scripts first run (a classic, `defer` or
     * module script, before the `load` event). The client delivers the snapshots it already holds right after `load`.
     * A handler registered later, for example in a component's effect, misses them.
     */
    on<T = unknown>(topic: string, handler: (data: T, revision: number) => void): void;

    /**
     * Proposes the action `name` to the resource, with a flat object of fields. The resource declared the action and
     * the type and range of each field in `dlmp.open_view`; the server drops anything else.
     *
     * The action carries the revision of the last snapshot the page received, and the server drops an action whose
     * revision the resource has already replaced. A page may send 20 actions at once and 10 per second after that;
     * the rest are dropped. `name` is `[a-z0-9_]`, 1 to 31 bytes; an action has up to 16 fields, each named like an
     * action, with strings of up to 255 bytes and all fields together within 1 KiB on the wire.
     */
    action(name: string, fields?: Readonly<Record<string, FieldValue>>): void;

    /**
     * Names the rectangles that take the mouse in a view opened with `input = "regions"`, up to 32. Call it again
     * whenever a panel moves, appears or disappears; an empty list gives the page no mouse at all.
     */
    setInputRegions(rects: readonly Rect[]): void;

    /** The revision of the last snapshot the page received; 0 before the first one. */
    readonly revision: number;

    /** Calls `handler` with the client's interface theme: at once if the page has it, and on every change. */
    onTheme(handler: (theme: Theme) => void): void;

    /** Calls `handler` with the local player's voice transmit state: at once if the page has it, and on every change. */
    onVoice(handler: (state: Voice) => void): void;

    /**
     * Calls `handler` with what the local player's HUD shows, `null` until the player is in the world: at once if the
     * page has it, and on every change.
     */
    onHud(handler: (hud: Hud | null) => void): void;

    /**
     * Hands the client the signed token (a compact JWT) an auth site gave the sign-in page. Only the sign-in view of
     * the server's auth resource is answered.
     */
    submitAuth(jwt: string): void;

    /**
     * Sends a request over the server's secure control channel: an action name (`[a-z0-9_]`, 1 to 32 bytes) and up to
     * 4 strings of up to 256 bytes. Only a view of the server's auth resource is answered. The promise is rejected
     * with an `Error` whose message names the reason when no answer comes.
     */
    secure(action: string, fields?: readonly string[]): Promise<SecureReply>;
  }
}

declare const darqlinemp: Darqlinemp.Bridge;

interface Window {
  readonly darqlinemp: Darqlinemp.Bridge;
}
