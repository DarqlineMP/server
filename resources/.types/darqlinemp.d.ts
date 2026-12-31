/**
 * JavaScript API for resource views, HUD pages and in-world screens.
 *
 * The client exposes the global `darqlinemp` object before any page script runs. A view displays snapshots
 * from the resource and requests actions. The server validates each request. See `dlmp.open_view` and
 * `View` in `dlmp.lua` and the examples in `docs/guides/views.md`.
 *
 * In-world screens (`[screens]` in `resource.toml`) receive `dlmp.send_screen` snapshots through `on`
 * at revision 0 and theme updates through `onTheme`. Screens receive no input, HUD data or voice state.
 * The client ignores `action` and `setInputRegions` on these pages.
 *
 * HUD pages (`[client].hud`) receive `dlmp.send_hud` snapshots, theme updates, voice state and HUD data.
 * The client accepts actions and input regions only while the resource gives the page focus with
 * `dlmp.focus_hud`. See `onFocus` for focus changes and `onChatInput` for chat input.
 * Both HUD pages and in-world screens reject `secure` requests with `forbidden`.
 *
 * Reference this file from a `tsconfig.json` (`"include": ["src", "../.types/darqlinemp.d.ts"]`) or from a plain
 * script with `/// <reference path="../.types/darqlinemp.d.ts" />` and `// @ts-check`.
 */
declare namespace Darqlinemp {
  /** A value accepted in an action field. */
  type FieldValue = boolean | number | string;

  /** A rectangle in CSS pixels, as returned by `Element.getBoundingClientRect()`. */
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

  /** A colored run of a chat line; `color` is `null` for the theme's text color. */
  interface ChatRun {
    text: string;
    color: number | null;
  }

  /**
   * A chat line for a custom HUD. Player messages include the author's ID, name and color.
   * A `null` color selects the theme's `color_name`. Server and client messages use colored text runs.
   */
  type ChatLine =
    | { player: number; name: string; color: number | null; text: string }
    | { player: null; text: string; runs: ChatRun[] };

  /**
   * Display values from the local game. Use server state for gameplay decisions.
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
     * Calls `handler` with the data and revision for each snapshot on `topic` sent by `view:send(topic, data)`.
     * Register handlers before the page's `load` event. The client delivers pending snapshots immediately
     * after `load`. Handlers registered later, such as in a component effect, miss those snapshots.
     */
    on<T = unknown>(topic: string, handler: (data: T, revision: number) => void): void;

    /**
     * Requests a server action with a flat object of fields. The server checks the action name and each
     * field's type and range against the declarations in `dlmp.open_view`. It discards invalid requests.
     * Each request includes the latest snapshot revision. The server ignores requests for stale revisions.
     * A page can send a burst of 20 actions, then 10 per second. Excess requests are dropped.
     * Action and field names must match `^[a-z0-9_]{1,31}$`. Each action can include up to
     * 16 fields. Strings are limited to 255 bytes and all encoded fields together to 1 KiB.
     */
    action(name: string, fields?: Readonly<Record<string, FieldValue>>): void;

    /**
     * Sets up to 32 rectangles that receive mouse input in a view opened with `input = "regions"`.
     * Update the list when a panel moves, appears or disappears. Pass an empty list to disable mouse input.
     */
    setInputRegions(rects: readonly Rect[]): void;

    /**
     * The latest snapshot revision, initially 0. Each HUD focus session starts at 0.
     * Only snapshots sent through the focused view change its revision. `dlmp.send_hud` leaves it unchanged.
     */
    readonly revision: number;

    /**
     * Calls `handler(true)` when the HUD page gains focus through `dlmp.focus_hud` and `handler(false)`
     * when it loses focus. If the page already has focus, the handler receives `true` immediately.
     */
    onFocus(handler: (focused: boolean) => void): void;

    /** Calls `handler` with the client's interface theme: at once if the page has it, and on every change. */
    onTheme(handler: (theme: Theme) => void): void;

    /** Calls `handler` with the local player's voice transmit state: at once if the page has it, and on every change. */
    onVoice(handler: (state: Voice) => void): void;

    /**
     * Reports the local player's HUD data whenever it changes. The handler receives the current value
     * immediately if available. The value is `null` until the player enters the world.
     */
    onHud(handler: (hud: Hud | null) => void): void;

    /**
     * Submits the compact JWT issued by the sign-in provider. The client accepts tokens only from
     * the sign-in view of the server's authentication resource.
     */
    submitAuth(jwt: string): void;

    /**
     * Receives each chat line on a HUD page with `[client] chat = true`. The client restores retained
     * lines when the page loads. Late subscribers receive up to 200 recent lines immediately.
     */
    onChat(handler: (line: ChatLine) => void): void;

    /**
     * For a HUD page that draws the chat: calls `handler` with `true` when the player opens the chat input with the chat
     * key, and `false` when it closes. While it is open the page has the keyboard: focus its input field then.
     */
    onChatInput(handler: (open: boolean) => void): void;

    /**
     * Sends a chat message or a command (starting with `/`) while chat input is open.
     * The client ignores calls when chat is closed and truncates lines to 256 characters.
     * The rate limit allows a burst of five lines, then two per second.
     */
    chat(text: string): void;

    /** Closes the chat input; Esc closes it as well. */
    closeChat(): void;

    /**
     * Sends a request over the secure control channel from a view of the authentication resource.
     * The action name is 1–32 bytes long and uses only lowercase ASCII letters, digits and underscores.
     * Each request accepts up to four strings of up to 256 bytes each. If no response arrives,
     * the promise rejects with an `Error` whose message describes the failure.
     */
    secure(action: string, fields?: readonly string[]): Promise<SecureReply>;
  }
}

declare const darqlinemp: Darqlinemp.Bridge;

interface Window {
  readonly darqlinemp: Darqlinemp.Bridge;
}
