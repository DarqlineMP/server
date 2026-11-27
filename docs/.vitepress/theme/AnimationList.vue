<script setup lang="ts">
import { computed, ref } from 'vue'
import { data } from '../catalog.data'

// Every animation by block, the way a script names it. The ones with a picture are marked.
const query = ref('')
const copied = ref('')
const all = data.filter((e) => e.kind === 'animation' && e.block)
const blocks = computed(() => {
  const text = query.value.trim().toLowerCase()
  const byBlock = new Map<string, { name: string; pictured: boolean }[]>()
  for (const e of all) {
    const block = e.block as string
    if (text && !`${block} ${e.name}`.toLowerCase().includes(text)) continue
    const names = byBlock.get(block) ?? []
    names.push({ name: e.name, pictured: Boolean(e.file) })
    byBlock.set(block, names)
  }
  return [...byBlock.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([block, names]) => ({ block, names: names.sort((a, b) => a.name.localeCompare(b.name)) }))
})
const count = computed(() => blocks.value.reduce((sum, b) => sum + b.names.length, 0))

let timer: ReturnType<typeof setTimeout> | undefined
async function copy(block: string, name: string) {
  try {
    await navigator.clipboard.writeText(`lib = "${block}", name = "${name}"`)
  } catch {
    return
  }
  copied.value = `${block}:${name}`
  clearTimeout(timer)
  timer = setTimeout(() => (copied.value = ''), 1200)
}
</script>

<template>
  <div class="list">
    <div class="list-bar">
      <input v-model="query" class="list-filter" type="search" placeholder="Filter by block or name" aria-label="Filter" />
      <span class="list-count">{{ count }} / {{ all.length }}</span>
    </div>
    <section v-for="b in blocks" :key="b.block" class="list-block">
      <h3 :id="`block-${b.block.toLowerCase()}`" class="list-title">
        {{ b.block }} <span class="list-size">{{ b.names.length }}</span>
      </h3>
      <ul class="list-names">
        <li v-for="n in b.names" :key="n.name">
          <button
            type="button"
            class="list-name"
            :class="{ pictured: n.pictured, done: copied === `${b.block}:${n.name}` }"
            :title="`Copy lib = &quot;${b.block}&quot;, name = &quot;${n.name}&quot;`"
            @click="copy(b.block, n.name)"
          >
            {{ copied === `${b.block}:${n.name}` ? 'copied' : n.name }}
          </button>
        </li>
      </ul>
    </section>
    <p v-if="!blocks.length" class="list-empty">Nothing matches “{{ query }}”.</p>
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
.list-count,
.list-size {
  color: var(--vp-c-text-3);
  font-family: var(--vp-font-family-mono);
  font-size: 13px;
  font-weight: 400;
  white-space: nowrap;
}
.list-block {
  padding: 14px 0;
  border-bottom: 1px solid var(--vp-c-divider);
}
.list-title {
  margin: 0 0 8px;
  padding: 0;
  border: 0;
  font-family: var(--vp-font-family-mono);
  font-size: 15px;
  letter-spacing: 0;
}
.list-names {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 14px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.list-names > li {
  margin: 0;
}
.list-name {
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
/* Shown with a picture in the themes above. */
.list-name.pictured {
  color: var(--vp-c-text-1);
  text-decoration: underline;
  text-decoration-color: var(--vp-c-brand-3);
  text-underline-offset: 3px;
}
.list-name.done {
  color: var(--forge);
}
.list-empty {
  color: var(--vp-c-text-3);
}
</style>
