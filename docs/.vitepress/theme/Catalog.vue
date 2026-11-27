<script setup lang="ts">
import { computed, ref } from 'vue'
import { withBase } from 'vitepress'
import { data, type CatalogEntry } from '../catalog.data'

// `group` shows one theme of animations, without the filter: the page gives each theme its own section.
const props = defineProps<{ kind: string; group?: string }>()

const query = ref('')
const copied = ref<number | null>(null)
const all = computed(() =>
  data.filter((e) => e.kind === props.kind && e.file && (props.group === undefined || e.group === props.group)),
)
const shown = computed(() => {
  const text = query.value.trim().toLowerCase()
  const match = (e: CatalogEntry) =>
    [String(e.id), e.name, e.model ?? '', e.block ?? '', e.anim ?? ''].some((s) => s.toLowerCase().includes(text))
  return text ? all.value.filter(match) : all.value
})

// An animation is taken by block and name, so its block takes the corner and a click copies both.
const isAnimation = computed(() => props.kind === 'animation')
function label(entry: CatalogEntry): string {
  return isAnimation.value ? (entry.block ?? '') : String(entry.id)
}
function copyText(entry: CatalogEntry): string {
  return isAnimation.value ? `lib = "${entry.block}", name = "${entry.name}"` : String(entry.id)
}

// The model id where the catalog lists the entry under another id, then what the game's files call the model; for a
// walking style, the walk it plays.
function detail(entry: CatalogEntry): string {
  if (entry.kind === 'walk') return `${entry.block} / ${entry.anim ?? entry.name}`
  return [entry.model_id === undefined ? '' : `model ${entry.model_id}`, entry.model].filter(Boolean).join(' · ')
}

let timer: ReturnType<typeof setTimeout> | undefined
async function copy(entry: CatalogEntry) {
  try {
    await navigator.clipboard.writeText(copyText(entry))
  } catch {
    return
  }
  copied.value = entry.id
  clearTimeout(timer)
  timer = setTimeout(() => (copied.value = null), 1200)
}
</script>

<template>
  <div class="sheet">
    <div v-if="group === undefined" class="sheet-bar">
      <input v-model="query" class="sheet-filter" type="search" placeholder="Filter by id or name" aria-label="Filter" />
      <span class="sheet-count">{{ shown.length }} / {{ all.length }}</span>
    </div>
    <ul class="sheet-grid">
      <li v-for="entry in shown" :key="entry.id">
        <button class="plate" type="button" :title="`Copy ${copyText(entry)}`" @click="copy(entry)">
          <span class="plate-id" :class="{ done: copied === entry.id }">{{
            copied === entry.id ? 'copied' : label(entry)
          }}</span>
          <img
            :src="withBase(`/catalog/${entry.file}`)"
            :alt="entry.name || `${kind} ${entry.id}`"
            loading="lazy"
            width="384"
            height="384"
          />
          <span v-if="entry.name" class="plate-name">{{ entry.name }}</span>
          <span v-if="detail(entry)" class="plate-detail">{{ detail(entry) }}</span>
        </button>
      </li>
    </ul>
    <p v-if="!shown.length" class="sheet-empty">Nothing matches “{{ query }}”.</p>
  </div>
</template>

<style scoped>
.sheet {
  margin-top: 24px;
}
.sheet-bar {
  display: flex;
  align-items: baseline;
  gap: 16px;
  padding-bottom: 12px;
  border-bottom: 1px solid var(--vp-c-border);
}
.sheet-filter {
  flex: 1;
  min-width: 0;
  padding: 6px 0;
  border: 0;
  background: none;
  color: var(--vp-c-text-1);
  font: inherit;
  font-size: 18px;
}
.sheet-filter::placeholder {
  color: var(--vp-c-text-3);
}
.sheet-filter:focus {
  outline: none;
}
.sheet-bar:focus-within {
  border-bottom-color: var(--vp-c-brand-3);
}
.sheet-count {
  color: var(--vp-c-text-3);
  font-family: var(--vp-font-family-mono);
  font-size: 13px;
  white-space: nowrap;
}

/* One sheet ruled into cells, not separate cards: each cell draws the rule into the gap right and below it, so the
   empty slots after a short last row stay blank. The sheet clips the rules past its right edge. */
.sheet-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(168px, 1fr));
  gap: 1px;
  margin: 0;
  padding: 0;
  overflow: hidden;
  border-bottom: 1px solid var(--vp-c-divider);
  list-style: none;
}
.sheet-grid > li {
  margin: 0;
  box-shadow: 1px 1px 0 var(--vp-c-divider);
}
.plate {
  position: relative;
  display: grid;
  width: 100%;
  height: 100%;
  padding: 14px 14px 12px;
  align-content: start;
  color: inherit;
  text-align: left;
  cursor: copy;
  transition: background-color 0.15s;
}
.plate:hover,
.plate:focus-visible {
  background: var(--vp-c-bg-soft);
  outline: none;
}
/* The id sits in the corner like a plate number; the name carries the cell. */
.plate-id {
  justify-self: start;
  max-width: 100%;
  overflow: hidden;
  padding: 1px 7px;
  border: 1px solid var(--vp-c-border);
  border-radius: 999px;
  color: var(--vp-c-text-2);
  font-family: var(--vp-font-family-mono);
  font-size: 12px;
  line-height: 18px;
  text-overflow: ellipsis;
  white-space: nowrap;
  transition:
    color 0.15s,
    border-color 0.15s;
}
.plate:hover .plate-id,
.plate:focus-visible .plate-id {
  border-color: var(--vp-c-brand-3);
  color: var(--vp-c-text-1);
}
.plate-id.done {
  border-color: var(--forge);
  color: var(--vp-c-text-1);
}
.plate img {
  width: 100%;
  height: auto;
  aspect-ratio: 1;
  margin: 2px 0 8px;
  transition: transform 0.2s ease-out;
}
.plate:hover img {
  transform: scale(1.06);
}
/* Names wrap rather than truncate; long animation names have no spaces, so they break anywhere. */
.plate-name {
  color: var(--vp-c-text-1);
  font-size: 15px;
  font-weight: 600;
  line-height: 20px;
  overflow-wrap: anywhere;
}
.plate-detail {
  color: var(--vp-c-text-3);
  font-family: var(--vp-font-family-mono);
  font-size: 12px;
  line-height: 18px;
  overflow-wrap: anywhere;
}
.sheet-empty {
  color: var(--vp-c-text-3);
}

@media (max-width: 640px) {
  .sheet-grid {
    grid-template-columns: repeat(2, 1fr);
  }
}
@media (prefers-reduced-motion: reduce) {
  .plate img {
    transition: none;
  }
  .plate:hover img {
    transform: none;
  }
}
</style>
