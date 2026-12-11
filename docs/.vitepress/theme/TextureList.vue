<script setup lang="ts">
import { computed, ref } from 'vue'
import { data } from '../textures.data'

// The models a filter matches: by id, by the name of the model or by a texture's name. A long list shows its first
// rows only.
const SHOWN = 200
const query = ref('')
const copied = ref('')
const matches = computed(() => {
  const text = query.value.trim().toLowerCase()
  if (!text) return data
  const id = /^\d+$/.test(text) ? Number(text) : -1
  return data.filter(([model, name, textures]) =>
    id >= 0 ? model === id : name.includes(text) || textures.some(([t]) => t.includes(text)),
  )
})
const rows = computed(() => matches.value.slice(0, SHOWN))

let timer: ReturnType<typeof setTimeout> | undefined
async function copy(texture: string) {
  try {
    await navigator.clipboard.writeText(texture)
  } catch {
    return
  }
  copied.value = texture
  clearTimeout(timer)
  timer = setTimeout(() => (copied.value = ''), 1200)
}
</script>

<template>
  <div class="list">
    <div class="list-bar">
      <input
        v-model="query"
        class="list-filter"
        type="search"
        placeholder="Filter by model id, model name or texture"
        aria-label="Filter"
      />
      <span class="list-count">{{ matches.length }} / {{ data.length }}</span>
    </div>
    <table class="list-table">
      <thead>
        <tr>
          <th>Model</th>
          <th>Name</th>
          <th>Textures</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="[model, name, textures] in rows" :key="model">
          <td class="list-id">{{ model }}</td>
          <td class="list-model">{{ name }}</td>
          <td>
            <span v-if="!textures.length" class="list-none">none</span>
            <button
              v-for="[t, width, height] in textures"
              :key="t"
              type="button"
              class="list-name"
              :class="{ done: copied === t }"
              :title="`Copy ${t}`"
              @click="copy(t)"
            >
              {{ copied === t ? 'copied' : t }} <span v-if="copied !== t" class="list-size">{{ width }} × {{ height }}</span>
            </button>
          </td>
        </tr>
      </tbody>
    </table>
    <p v-if="matches.length > SHOWN" class="list-more">
      The first {{ SHOWN }} of {{ matches.length }}; narrow the filter to see the rest.
    </p>
    <p v-if="!matches.length" class="list-empty">Nothing matches “{{ query }}”.</p>
  </div>
</template>

<style scoped>
.list {
  margin-top: 24px;
}
.list-bar {
  display: flex;
  align-items: baseline;
  gap: 16px;
  padding-bottom: 12px;
  border-bottom: 1px solid var(--vp-c-border);
}
.list-filter {
  flex: 1;
  min-width: 0;
  padding: 6px 0;
  border: 0;
  background: none;
  color: var(--vp-c-text-1);
  font: inherit;
  font-size: 18px;
}
.list-filter::placeholder {
  color: var(--vp-c-text-3);
}
.list-filter:focus {
  outline: none;
}
.list-bar:focus-within {
  border-bottom-color: var(--vp-c-brand-3);
}
.list-count {
  color: var(--vp-c-text-3);
  font-family: var(--vp-font-family-mono);
  font-size: 13px;
  white-space: nowrap;
}
.list-table {
  display: table;
  width: 100%;
  margin: 0;
}
.list-table td {
  vertical-align: top;
}
.list-id,
.list-model {
  font-family: var(--vp-font-family-mono);
  font-size: 13px;
  white-space: nowrap;
}
.list-id {
  text-align: right;
}
.list-name {
  margin-right: 14px;
  color: var(--vp-c-text-2);
  font-family: var(--vp-font-family-mono);
  font-size: 13px;
  line-height: 22px;
  cursor: copy;
}
.list-name:hover,
.list-name:focus-visible {
  color: var(--vp-c-text-1);
  outline: none;
}
.list-name.done {
  color: var(--vp-c-brand-1);
}
.list-size {
  margin-left: 2px;
  color: var(--vp-c-text-3);
  font-size: 11px;
}
.list-none,
.list-more,
.list-empty {
  color: var(--vp-c-text-3);
  font-size: 13px;
}
</style>
