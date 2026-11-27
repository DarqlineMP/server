<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { mountThemeEditor } from './themeEditor.js'

const root = ref<HTMLElement>()
onMounted(() => mountThemeEditor(root.value!))
</script>

<template>
  <div ref="root" class="theme-editor">
    <div class="intro">
      <h1>Theme editor</h1>
      <p>
        Customize your server's built-in UI, preview the result, and copy the Lua code into your resource. Every field
        is described in <a href="/api/hud-and-theme#dlmp-set_ui_theme"><code>dlmp.set_ui_theme</code></a>.
      </p>
    </div>

    <div class="work">
      <section class="left" aria-label="Preview">
        <div class="bar" id="screens"></div>
        <canvas id="game" width="1920" height="1080" role="img" aria-label="Preview of the built-in UI with the current theme"></canvas>
        <div class="bar">
          <span class="label">Backdrop</span>
          <span class="bar" id="scenes"></span>
          <label class="file">Use my screenshot<input type="file" id="shot" accept="image/*" /></label>
        </div>
        <div class="group" id="mapbar" hidden>
          <div class="checks" id="mapstates"></div>
          <p class="hint">
            While the menu is open, notifications appear to its right. Objective markers follow the world and the form
            is centered on the screen, so neither has a place on this map. Boxes of text widgets are typical sizes:
            long names make them wider.
          </p>
          <h2>Overlaps in this state</h2>
          <ul class="overlaps" id="overlaps"></ul>
        </div>
        <p class="hint">
          Check the theme on the bright scene too: text has to stay readable on the brightest frame your map has. The
          preview runs in your browser, screenshots are not uploaded.
        </p>
      </section>

      <section class="right" aria-label="Theme">
        <div class="group">
          <h2>Start from</h2>
          <div class="bar" id="presets"></div>
        </div>
        <div class="group">
          <h2>Colors</h2>
          <div class="colors" id="colors"></div>
          <p class="hint" id="contrast" role="status"></p>
        </div>
        <div class="group">
          <h2>Line and darkness</h2>
          <div id="look" class="group"></div>
        </div>
        <div class="group">
          <h2>Text</h2>
          <div class="pick">
            <label for="font">Font</label>
            <select id="font"><option value="sans">Sans</option><option value="mono">Mono</option></select>
          </div>
          <div id="text" class="group"></div>
          <div class="pick">
            <label for="speed_unit">Speed unit</label>
            <select id="speed_unit"><option value="kmh">km/h</option><option value="mph">mph</option></select>
          </div>
          <div class="pick">
            <label for="voice_place">Voice indicator place</label>
            <select id="voice_place">
              <option value="bottom">Bottom</option>
              <option value="top">Top</option>
              <option value="bottom_left">Bottom left</option>
              <option value="bottom_right">Bottom right</option>
            </select>
          </div>
          <div class="pick"><label for="label">Corner name</label><input id="label" placeholder="DarqlineMP" /></div>
          <div class="pick"><label for="label_accent">Name, accent part</label><input id="label_accent" /></div>
          <div class="pick">
            <label for="label_note">Player name override</label><input id="label_note" placeholder="the player's name" />
          </div>
        </div>
        <div class="group">
          <h2>Chat</h2>
          <div id="chat" class="group"></div>
        </div>
        <div class="group">
          <h2>Show</h2>
          <div class="checks" id="shows"></div>
        </div>
        <div class="group">
          <h2>Radar</h2>
          <p class="hint">
            The built-in radar shows the game's minimap with its blips in a shape and a frame of the theme. The game's
            own radar has neither setting.
          </p>
          <div class="pick">
            <label for="radar_mode">Drawn by</label>
            <select id="radar_mode">
              <option value="game">Game</option>
              <option value="core">Built-in</option>
              <option value="hidden">Hidden</option>
            </select>
          </div>
          <fieldset id="radar-look" class="group">
            <div class="pick">
              <label for="radar_shape">Shape</label>
              <select id="radar_shape">
                <option value="circle">Circle</option>
                <option value="square">Square</option>
                <option value="rect_bevel">Rectangle, bevelled corner</option>
                <option value="rect_round">Rectangle, rounded corners</option>
              </select>
            </div>
            <div id="radar" class="group"></div>
            <div class="pick">
              <label for="radar_frame_gradient">Frame gradient</label>
              <select id="radar_frame_gradient">
                <option value="none">None</option>
                <option value="vertical">Top to bottom</option>
                <option value="horizontal">Left to right</option>
                <option value="diagonal">Diagonal</option>
                <option value="around">Around</option>
              </select>
            </div>
          </fieldset>
          <div id="radar-view" class="group">
            <div class="pick">
              <label for="radar_rotation">Turns</label>
              <select id="radar_rotation">
                <option value="camera">With the camera</option>
                <option value="north">North up</option>
              </select>
            </div>
            <label><input type="checkbox" id="radar_zoom_out" /> Player can zoom out (Z)</label>
          </div>
          <p class="hint">
            Range, turn and zoom-out act on the radar whoever draws it. The range is a share of the game's own, which
            still widens at speed in a vehicle.
          </p>
        </div>
        <div class="group">
          <h2>Game HUD</h2>
          <p class="hint">
            Who draws each part of the game's own HUD (the game, the built-in UI in the theme's colors, or nobody), its
            place and its scale (0.75 to 1.5). Parts that share a place stack in a column. The Screen map shows the
            result; a part left to the game is a stand-in there, not the game's art.
          </p>
          <div class="pick">
            <label for="hud_show">Shown</label>
            <select id="hud_show">
              <option value="context">On demand</option>
              <option value="always">Always</option>
            </select>
          </div>
          <p class="hint">
            On demand, the health, armor, breath and money show for a few seconds on the player's key (Left Alt by
            default) and when they change, breath also under water; the weapon shows while it is in hands. The Screen
            map's states preview each case.
          </p>
          <div class="pick">
            <label for="hud_arrangement">Arrangement</label>
            <select id="hud_arrangement">
              <option value="column">Column, clock on the radar</option>
              <option value="game">As the game arranges it</option>
            </select>
          </div>
          <div id="places" class="group"></div>
          <p class="hint" id="places-note"></p>
          <div class="pick">
            <label for="font_money">Money face</label>
            <select id="font_money">
              <option value="strong">Text, bold</option>
              <option value="text">Text</option>
              <option value="mono">Mono</option>
              <option value="oxanium">Oxanium</option>
              <option value="teko">Teko</option>
            </select>
          </div>
        </div>
      </section>
    </div>

    <section class="code" aria-label="Code">
      <div class="block">
        <h2>Your theme</h2>
        <div class="lua"><pre id="lua"></pre></div>
        <div class="bar">
          <button id="copy" class="primary">Copy code</button>
          <button id="link">Copy link to this theme</button>
          <button id="reset">Reset to default</button>
        </div>
        <p class="hint">
          Only the fields that differ from the default are listed. Call it from a resource; the theme stays until that
          resource calls <code>dlmp.reset_ui_theme()</code> or stops.
        </p>
      </div>
      <div class="block">
        <h2>Open an existing theme</h2>
        <textarea
          id="paste"
          spellcheck="false"
          aria-label="Paste a dlmp.set_ui_theme call"
          placeholder="Paste a dlmp.set_ui_theme({ ... }) call"
        ></textarea>
        <div class="bar"><button id="load">Open theme</button></div>
        <p class="hint" id="pasteNote" role="status"></p>
      </div>
    </section>
  </div>
</template>

<!-- Not scoped: themeEditor.js builds most controls at run time, and those carry no scope attribute. -->
<style>
.theme-editor {
  --base: var(--vp-c-bg);
  display: grid;
  gap: 32px;
  max-width: var(--vp-layout-max-width);
  margin: 0 auto;
  padding: 40px 32px 64px;
  font-size: 16px;
  line-height: 1.6;
}

.theme-editor [hidden] {
  display: none !important;
}

.theme-editor a {
  color: var(--vp-c-brand-1);
  text-decoration: underline;
  text-decoration-thickness: 1px;
  text-underline-offset: 3px;
}

.theme-editor a:hover {
  color: var(--vp-c-brand-2);
}

.theme-editor a > code {
  color: inherit;
}

.theme-editor code {
  font-family: var(--vp-font-family-mono);
  font-size: var(--vp-code-font-size);
  color: var(--vp-code-color);
  background: var(--vp-code-bg);
  padding: 2px 6px;
}

.theme-editor .intro {
  display: grid;
  gap: 12px;
}

.theme-editor h1 {
  font-size: 32px;
  font-weight: 600;
  line-height: 40px;
  letter-spacing: -0.02em;
}

.theme-editor .intro p {
  color: var(--vp-c-text-2);
  font-size: 17px;
  line-height: 28px;
  max-width: 46em;
}

.theme-editor h2 {
  font-size: 16px;
  font-weight: 600;
  line-height: 24px;
}

.theme-editor .work {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 360px;
  gap: 32px;
  align-items: start;
}

.theme-editor .left {
  display: grid;
  gap: 14px;
  min-width: 0;
}

.theme-editor canvas {
  display: block;
  width: 100%;
  height: auto;
  aspect-ratio: 16 / 9;
  background: #000;
  border: 1px solid var(--vp-c-border);
}

.theme-editor .bar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.theme-editor .label {
  color: var(--vp-c-text-2);
  font-size: 15px;
  margin-right: 4px;
}

/* A clip-path cuts a border away with the corner, so the border is the button's own background and ::before lays the
   fill 1px inside it, cut 45° along the same diagonal: the inner cut is 10 - 2 + √2 px. The fill sits on --base, the
   color under the button, so a translucent fill does not let the border color through. */
.theme-editor button,
.theme-editor .file {
  --edge: var(--vp-button-alt-border);
  --fill: var(--vp-button-alt-bg);
  position: relative;
  isolation: isolate;
  font-size: 15px;
  font-weight: 600;
  line-height: 20px;
  color: var(--vp-button-alt-text);
  background: var(--edge);
  padding: 9px 18px 9px 14px;
  cursor: pointer;
  clip-path: polygon(0 0, 100% 0, 100% calc(100% - 10px), calc(100% - 10px) 100%, 0 100%);
}

.theme-editor button::before,
.theme-editor .file::before {
  content: '';
  position: absolute;
  inset: 1px;
  z-index: -1;
  background: linear-gradient(var(--fill), var(--fill)), var(--base);
  clip-path: polygon(0 0, 100% 0, 100% calc(100% - 9.41px), calc(100% - 9.41px) 100%, 0 100%);
  transition: background 0.2s;
}

.theme-editor button:hover,
.theme-editor .file:hover {
  --fill: var(--vp-button-alt-hover-bg);
}

.theme-editor button[aria-pressed='true'] {
  --edge: var(--route);
  --fill: var(--vp-c-brand-soft);
}

.theme-editor button.primary {
  --edge: var(--vp-button-brand-bg);
  --fill: var(--vp-button-brand-bg);
  color: var(--vp-button-brand-text);
}

.theme-editor button.primary:hover {
  --edge: var(--vp-button-brand-hover-bg);
  --fill: var(--vp-button-brand-hover-bg);
}

.theme-editor button:focus-visible,
.theme-editor .file:focus-within {
  outline: 2px solid var(--route);
  outline-offset: -4px;
}

.theme-editor .file input {
  position: absolute;
  opacity: 0;
  width: 1px;
  height: 1px;
}

/* The settings scroll on their own beside the preview, so the preview stays in view while they change. */
.theme-editor .right {
  --base: var(--vp-c-bg-alt);
  position: sticky;
  top: calc(var(--vp-nav-height) + 16px);
  max-height: calc(100vh - var(--vp-nav-height) - 32px);
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-width: thin;
  min-width: 0;
  background: var(--vp-c-bg-alt);
  border: 1px solid var(--vp-c-divider);
}

.theme-editor .right > .group {
  padding: 18px 20px;
}

.theme-editor .right > .group + .group {
  border-top: 1px solid var(--vp-c-divider);
}

.theme-editor .group {
  display: grid;
  gap: 12px;
  align-content: start;
}

/* Settings that apply in one mode only: off in the others. */
.theme-editor fieldset.group {
  min-width: 0;
  margin: 0;
  padding: 0;
  border: 0;
}

.theme-editor fieldset.group:disabled {
  opacity: 0.4;
}

.theme-editor .colors {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px 14px;
}

.theme-editor .color {
  display: grid;
  grid-template-columns: 32px minmax(0, 1fr);
  gap: 10px;
  align-items: center;
  font-size: 15px;
  line-height: 1.3;
}

.theme-editor input[type='color'] {
  width: 32px;
  height: 26px;
  padding: 0;
  border: 1px solid var(--vp-c-border);
  background: none;
  cursor: pointer;
}

.theme-editor input[type='color']::-webkit-color-swatch-wrapper {
  padding: 0;
}

.theme-editor input[type='color']::-webkit-color-swatch {
  border: 0;
}

.theme-editor input[type='color']::-moz-color-swatch {
  border: 0;
}

.theme-editor .hint {
  color: var(--vp-c-text-2);
  font-size: 14px;
  line-height: 1.45;
}

.theme-editor .color small {
  display: block;
  color: var(--vp-c-text-3);
  font-size: 13px;
}

.theme-editor .range {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 2px 10px;
  align-items: baseline;
  font-size: 15px;
}

.theme-editor .range input {
  grid-column: 1 / -1;
  width: 100%;
  margin: 4px 0 0;
}

.theme-editor .range output {
  color: var(--vp-c-text-2);
  font-family: var(--vp-font-family-mono);
  font-size: 13.5px;
}

.theme-editor input[type='range'],
.theme-editor input[type='checkbox'] {
  accent-color: var(--route);
}

.theme-editor .checks {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 6px 14px;
  font-size: 15px;
}

.theme-editor .checks label {
  display: flex;
  gap: 8px;
  align-items: center;
  cursor: pointer;
}

.theme-editor .checks input {
  margin: 0;
  width: 15px;
  height: 15px;
}

.theme-editor .pick {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 150px;
  gap: 12px;
  align-items: center;
  font-size: 15px;
}

/* A game HUD component: its name, who draws it, its place and a narrow scale. */
.theme-editor .pick.place {
  grid-template-columns: minmax(0, 1fr) 68px 108px 42px;
  gap: 4px;
  font-size: 13.5px;
}

.theme-editor .pick.place select,
.theme-editor .pick.place input {
  font-size: 13px;
  padding: 5px 6px;
}

.theme-editor .pick.place select {
  padding-right: 18px;
  background-position: right 6px center;
}

.theme-editor .pick input,
.theme-editor select {
  width: 100%;
  min-width: 0;
  font-family: inherit;
  font-size: 15px;
  line-height: 20px;
  color: var(--vp-c-text-1);
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-border);
  padding: 6px 10px;
  transition: border-color 0.2s;
}

.theme-editor select {
  padding-right: 30px;
  cursor: pointer;
  background: var(--vp-c-bg)
    url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='6'%3E%3Cpath d='M1 1l4 4 4-4' fill='none' stroke='%23a4a9c4' stroke-width='1.5'/%3E%3C/svg%3E")
    no-repeat right 11px center;
}

.theme-editor input::placeholder,
.theme-editor textarea::placeholder {
  color: var(--vp-c-text-3);
}

.theme-editor input:hover,
.theme-editor select:hover,
.theme-editor textarea:hover {
  border-color: var(--vp-c-text-2);
}

.theme-editor input:focus,
.theme-editor select:focus,
.theme-editor textarea:focus {
  border-color: var(--route);
}

.theme-editor .warn {
  color: var(--signal);
}

.theme-editor .overlaps {
  list-style: disc;
  padding-left: 18px;
  font-size: 15px;
  color: var(--vp-c-text-2);
}

.theme-editor .code {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 32px;
}

.theme-editor .block {
  display: grid;
  /* A long line of the theme scrolls inside its block. */
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  align-content: start;
  min-width: 0;
}

.theme-editor .lua {
  position: relative;
  background: var(--vp-code-block-bg);
  border: 1px solid var(--vp-c-border);
  border-top: 2px solid var(--forge);
}

.theme-editor .lua::before {
  content: 'lua';
  position: absolute;
  top: 2px;
  right: 10px;
  font-size: 12px;
  font-weight: 500;
  color: var(--vp-c-text-3);
}

.theme-editor pre,
.theme-editor textarea {
  margin: 0;
  width: 100%;
  min-height: 160px;
  padding: 20px 24px;
  font-family: var(--vp-font-family-mono);
  font-size: 13.5px;
  line-height: 1.7;
  color: #e1e4e8;
}

.theme-editor pre {
  overflow-x: auto;
}

.theme-editor textarea {
  display: block;
  resize: vertical;
  background: var(--vp-code-block-bg);
  border: 1px solid var(--vp-c-border);
}

.theme-editor .lua .k {
  color: #f97583;
}

.theme-editor .lua .s {
  color: #9ecbff;
}

.theme-editor .lua .n {
  color: #79b8ff;
}

.theme-editor .lua .f {
  color: #b392f0;
}

.theme-editor .lua .c {
  color: #6a737d;
}

@media (max-width: 1080px) {
  .theme-editor .work,
  .theme-editor .code {
    grid-template-columns: minmax(0, 1fr);
  }

  .theme-editor .right {
    position: static;
    max-height: none;
    overflow-y: visible;
  }
}

@media (max-width: 767px) {
  .theme-editor {
    padding: 24px 24px 48px;
  }

  .theme-editor h1 {
    font-size: 28px;
    line-height: 36px;
  }

  .theme-editor .right > .group {
    padding: 16px;
  }
}
</style>
