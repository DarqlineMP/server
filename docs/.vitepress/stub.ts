// Builds the API reference pages from the Lua type stub, resources/.types/dlmp.lua: the stub is the only copy of the
// API's documentation, and the site renders it. The parser is strict on purpose: a line it cannot place fails the build,
// so the reference never silently drops part of the stub.

import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

export const STUB_PATH = fileURLToPath(new URL('../../resources/.types/dlmp.lua', import.meta.url))

export interface Field {
  name: string
  optional: boolean
  type: string
  desc: string
}

export interface Ret {
  type: string
  name: string
  desc: string
}

export type Item =
  | { kind: 'class'; name: string; base: string; desc: string; fields: Field[] }
  | { kind: 'alias'; name: string; type: string; values: string[]; desc: string }
  | {
      kind: 'function'
      name: string
      args: string[]
      desc: string
      params: Field[]
      returns: Ret[]
      // Other call forms from `---@overload fun(...)`, as `name(arg: type, ...): returns`.
      overloads: string[]
    }

export interface Page {
  slug: string
  title: string
  group: 'handles' | 'namespace'
  intro: string
  items: Item[]
}

const REGIONS: Record<string, Page['group']> = { 'Opaque handles': 'handles', 'The dlmp namespace': 'namespace' }
const RULE = /^-{20,}$/
const SECTION = /^-- --- (.+) ---$/
const FUNCTION = /^function ([\w.:]+)\(([^)]*)\) end$/
const TABLE = /^(?:local )?(\w+) = \{\}$/

class StubError extends Error {
  constructor(line: number, message: string) {
    super(`resources/.types/dlmp.lua:${line}: ${message}`)
  }
}

// Reads one type expression from `s` at `i`: a space ends it only outside brackets, and `a | b` and the `:` of a
// `fun(...): ret` keep it going. Returns the type and the index after it.
function readType(s: string, i: number, line: number): [string, number] {
  const start = i
  let depth = 0
  while (i < s.length) {
    const c = s[i]
    if ('([{<'.includes(c)) depth++
    else if (')]}>'.includes(c)) {
      // `->` never occurs in a type; a lone `>` closes `table<...>`.
      depth--
      if (depth < 0) throw new StubError(line, `unbalanced type: ${s.slice(start)}`)
      if (depth === 0 && c === ')' && s[i + 1] === ':') {
        i += 2
        while (s[i] === ' ') i++
        continue
      }
    } else if (depth === 0 && (c === ' ' || c === ',')) {
      const rest = s.slice(i).trimStart()
      if (c === ' ' && rest.startsWith('|') && !rest.startsWith('|-')) {
        i += s.length - i - rest.length
        continue
      }
      if (c === ' ' && s[i - 1] === '|') {
        i++
        continue
      }
      break
    }
    i++
  }
  if (depth !== 0) throw new StubError(line, `unbalanced type: ${s.slice(start)}`)
  const type = s.slice(start, i).replace(/\s*\|\s*/g, '|')
  if (!type) throw new StubError(line, 'missing type')
  return [type, i]
}

function parseField(rest: string, line: number): Field {
  const m = /^(\w+|\.\.\.)(\?)?\s+/.exec(rest)
  if (!m) throw new StubError(line, `expected a name and a type: ${rest}`)
  const [type, end] = readType(rest, m[0].length, line)
  return { name: m[1], optional: Boolean(m[2]), type, desc: rest.slice(end).trim() }
}

// `---@return T [name] [desc]`, or several `T name` pairs separated by commas.
function parseReturns(rest: string, line: number): Ret[] {
  const out: Ret[] = []
  let i = 0
  for (;;) {
    const [type, end] = readType(rest, i, line)
    i = end
    const m = /^\s*(\w+|\.\.\.)?/.exec(rest.slice(i))!
    const name = m[1] ?? ''
    i += m[0].length
    if (name && rest[i] === ',') {
      out.push({ type, name, desc: '' })
      i++
      while (rest[i] === ' ') i++
      continue
    }
    out.push({ type, name, desc: rest.slice(i).trim() })
    return out
  }
}

// `---@overload fun(self: T, a: A, ...): R` of the function `name`, as the call form `name(a: A, ...): R`; a method's
// `self` is the receiver, not an argument.
function parseOverload(rest: string, name: string, line: number): string {
  const sig = rest.trim()
  if (!sig.startsWith('fun(')) throw new StubError(line, `expected @overload fun(...): ${rest}`)
  // The argument list ends at the parenthesis that closes `fun(`; a function type among the returns has its own.
  let close = 4
  for (let depth = 1; close < sig.length; close++) {
    if (sig[close] === '(') depth++
    else if (sig[close] === ')' && --depth === 0) break
  }
  const after = sig.slice(close + 1).trim()
  if (close >= sig.length || (after && !after.startsWith(':')))
    throw new StubError(line, `expected @overload fun(...): ${rest}`)
  const returns = after.slice(1).trim()
  const args: string[] = []
  let depth = 0
  let start = 0
  const list = sig.slice(4, close)
  for (let i = 0; i <= list.length; i++) {
    const c = list[i]
    if (c && '([{<'.includes(c)) depth++
    else if (c && ')]}>'.includes(c)) depth--
    else if (i === list.length || (c === ',' && depth === 0)) {
      const arg = list.slice(start, i).trim()
      if (arg) args.push(arg)
      start = i + 1
    }
  }
  if (depth !== 0) throw new StubError(line, `unbalanced @overload: ${rest}`)
  if (name.includes(':')) {
    if (!/^self\s*:/.test(args[0] ?? '')) throw new StubError(line, `@overload of method ${name} without self`)
    args.shift()
  }
  return `${name}(${args.join(', ')})${returns ? ': ' + returns : ''}`
}

interface Block {
  line: number
  lines: { n: number; text: string }[]
}

// Turns a block of `---` lines into its items: the classes and aliases it declares, or, with `decl`, one function.
function parseBlock(block: Block, decl: RegExpExecArray | null, declLine: number): Item[] {
  const items: Item[] = []
  const desc: string[] = []
  let fn: Extract<Item, { kind: 'function' }> | null = null
  if (decl) {
    const args = decl[2]
      .split(',')
      .map((a) => a.trim())
      .filter(Boolean)
    fn = { kind: 'function', name: decl[1], args, desc: '', params: [], returns: [], overloads: [] }
  }
  let annotated = false
  let target: { desc: string } | null = null
  for (const { n, text } of block.lines) {
    const body = text.slice(3)
    const tag = /^@(\w+)\s*(.*)$/.exec(body)
    if (!tag) {
      if (body.startsWith('|')) {
        const last = items.at(-1)
        if (last?.kind !== 'alias' || last.type) throw new StubError(n, '`---|` outside an enumerated alias')
        last.values.push(body.slice(1).trim())
        continue
      }
      // A plain line after an annotation continues that annotation's description, as LuaLS reads it.
      if (annotated) {
        if (!target) throw new StubError(n, 'a description line after an annotation that has none')
        target.desc = `${target.desc} ${body.trim()}`.trim()
      } else desc.push(body)
      continue
    }
    annotated = true
    const [, name, rest] = tag
    target = null
    if (name === 'meta') continue
    if (name === 'class') {
      const m = /^(\w+)(?:\s*:\s*(\w+))?\s*(.*)$/.exec(rest)
      if (!m) throw new StubError(n, `bad class: ${rest}`)
      items.push({ kind: 'class', name: m[1], base: m[2] ?? '', desc: m[3], fields: [] })
      target = items.at(-1)!
    } else if (name === 'alias') {
      const m = /^(\w+)\s*(.*)$/.exec(rest)
      if (!m) throw new StubError(n, `bad alias: ${rest}`)
      if (m[2]) {
        const [type, end] = readType(m[2], 0, n)
        items.push({ kind: 'alias', name: m[1], type, values: [], desc: m[2].slice(end).trim() })
      } else items.push({ kind: 'alias', name: m[1], type: '', values: [], desc: '' })
    } else if (name === 'field') {
      const last = items.at(-1)
      if (last?.kind !== 'class') throw new StubError(n, '@field outside a class')
      target = parseField(rest, n)
      last.fields.push(target)
    } else if (name === 'param' && fn) {
      const p = parseField(rest, n)
      if (!fn.args.includes(p.name)) throw new StubError(n, `@param ${p.name} is not an argument of ${fn.name}`)
      fn.params.push(p)
      target = p
    } else if (name === 'return' && fn) {
      fn.returns.push(...parseReturns(rest, n))
      target = fn.returns.at(-1)!
    } else if (name === 'overload' && fn) {
      fn.overloads.push(parseOverload(rest, fn.name, n))
    } else throw new StubError(n, `unexpected @${name}`)
  }
  const text = desc.join('\n').trim()
  if (fn) {
    if (items.length) throw new StubError(declLine, `a type declared in the doc block of ${fn.name}`)
    fn.desc = text
    // Keep the arguments' order; an argument without @param still shows.
    fn.params = fn.args.map(
      (a) => fn.params.find((p) => p.name === a) ?? { name: a, optional: false, type: '', desc: '' },
    )
    return [fn]
  }
  if (!items.length) throw new StubError(block.line, 'a doc block that declares nothing')
  const first = items[0]
  first.desc = [text, first.desc].filter(Boolean).join('\n\n')
  for (const item of items) {
    if (item.kind === 'alias' && !item.type && !item.values.length)
      throw new StubError(block.line, `empty alias ${item.name}`)
  }
  return items
}

const slugify = (s: string) =>
  s
    .replace(/([a-z])([A-Z])/g, '$1-$2')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')

export function parseStub(source = readFileSync(STUB_PATH, 'utf8')): Page[] {
  const lines = source.replace(/\r\n/g, '\n').split('\n')
  const pages: Page[] = []
  let group: Page['group'] | null = null
  let page: Page | null = null
  let block: Block | null = null
  let introOpen = false

  const add = (items: Item[], line: number) => {
    for (const item of items) {
      if (group === 'handles' && item.kind === 'class') {
        page = { slug: slugify(item.name), title: item.name, group, intro: '', items: [] }
        pages.push(page)
      }
      if (!page) throw new StubError(line, `${item.name} stands outside any page`)
      page.items.push(item)
    }
  }

  for (let i = 0; i < lines.length; i++) {
    const n = i + 1
    const text = lines[i]
    if (text.startsWith('---') && !RULE.test(text)) {
      block ??= { line: n, lines: [] }
      block.lines.push({ n, text })
      introOpen = false
      continue
    }
    const fn = FUNCTION.exec(text)
    const table = TABLE.exec(text)
    if (fn) {
      if (!group) throw new StubError(n, 'a function before the first region')
      add(parseBlock(block ?? { line: n, lines: [] }, fn, n), n)
      block = null
    } else if (table) {
      const items = block ? parseBlock(block, null, n) : []
      const owner = items.at(-1)
      if (owner?.kind !== 'class' || owner.name.toLowerCase() !== table[1].toLowerCase())
        throw new StubError(n, `${table[1]} = {} does not follow its class`)
      add(items, n)
      block = null
    } else if (text.trim() === '') {
      if (block) {
        if (!group) {
          if (block.lines.some((l) => l.text !== '---@meta'))
            throw new StubError(block.line, 'a declaration before the first region')
        } else add(parseBlock(block, null, n), n)
      }
      block = null
      introOpen = false
    } else if (RULE.test(text)) {
      const title = /^-- (.+)$/.exec(lines[i + 1] ?? '')?.[1] ?? ''
      if (!(title in REGIONS) || !RULE.test(lines[i + 2] ?? '')) throw new StubError(n, `unknown region: ${title}`)
      if (block) throw new StubError(n, 'a doc block runs into a region')
      group = REGIONS[title]
      page = null
      i += 2
    } else if (SECTION.test(text)) {
      if (group !== 'namespace') throw new StubError(n, 'a section outside the dlmp namespace region')
      if (block) throw new StubError(n, 'a doc block runs into a section')
      const title = SECTION.exec(text)![1]
      page = { slug: slugify(title), title, group, intro: '', items: [] }
      pages.push(page)
      introOpen = true
    } else if (text.startsWith('-- ') || text === '--') {
      if (introOpen && page) page.intro += (page.intro ? '\n' : '') + text.slice(3)
      else if (group) throw new StubError(n, 'a plain comment outside a section introduction')
    } else throw new StubError(n, `unexpected line: ${text}`)
  }
  if (block) add(parseBlock(block, null, lines.length), lines.length)

  const slugs = new Set<string>()
  for (const p of pages) {
    if (slugs.has(p.slug)) throw new Error(`two API pages are named ${p.slug}`)
    if (!p.items.length) throw new Error(`the API page ${p.slug} is empty`)
    slugs.add(p.slug)
  }
  return pages
}

// The anchor of an item on its page: a type keeps its name, a function its name with `-` for `.` and `:`.
export const anchorOf = (item: Item) => (item.kind === 'function' ? item.name.replace(/[.:]/g, '-') : item.name)

export const BASE = '/api/'

// Where each class, alias and function is documented: `name -> url`.
export function indexOf(pages: Page[]): Map<string, string> {
  const index = new Map<string, string>()
  for (const page of pages) {
    page.items.forEach((item, i) => {
      const top = page.group === 'handles' && i === 0
      index.set(item.name, BASE + page.slug + (top ? '' : '#' + anchorOf(item)))
    })
  }
  return index
}

const ENTITIES: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  '[': '&#91;',
  ']': '&#93;',
  '*': '&#42;',
  _: '&#95;',
  '`': '&#96;',
  '{': '&#123;',
  '}': '&#125;',
  '\\': '&#92;',
}
const escapeMd = (s: string) => s.replace(/[&<>"[\]*_`{}\\]/g, (c) => ENTITIES[c])

// A type as inline HTML, its known names linked to their entries.
function typeHtml(type: string, index: Map<string, string>): string {
  if (!type) return ''
  const html = type.replace(/[A-Za-z_]\w*|[^A-Za-z_]+/g, (tok) =>
    index.has(tok) ? `<a href="${index.get(tok)}">${escapeMd(tok)}</a>` : escapeMd(tok),
  )
  return `<code v-pre class="api-type">${html}</code>`
}

// The stub's prose as page Markdown: a code span that names an entry links to it; `<` and `{{` outside code are text.
function prose(text: string, index: Map<string, string>): string {
  return text
    .split(/(`[^`\n]+`)/)
    .map((part, i) => {
      if (i % 2) {
        const url = index.get(part.slice(1, -1).replace(/\(\)$/, ''))
        return url ? `[${part}](${url})` : part
      }
      return part.replace(/</g, '&lt;').replace(/\{\{/g, '&#123;&#123;')
    })
    .join('')
}

const entry = (label: string, type: string, desc: string, index: Map<string, string>) =>
  `- ${label}${type ? ' ' + typeHtml(type, index) : ''}${desc ? ' — ' + prose(desc, index) : ''}`

function renderItem(item: Item, level: string, index: Map<string, string>): string[] {
  const out: string[] = []
  if (level) out.push(`${level} \`${item.name}\` {#${anchorOf(item)}}`, '')
  if (item.desc) out.push(prose(item.desc, index), '')
  if (item.kind === 'class') {
    if (item.base) out.push(`Has every field of ${typeHtml(item.base, index)}.`, '')
    if (item.fields.length) {
      out.push('**Fields**', '')
      for (const f of item.fields)
        out.push(entry(`\`${f.name}\`${f.optional ? ' (optional)' : ''}`, f.type, f.desc, index))
      out.push('')
    }
  } else if (item.kind === 'alias') {
    if (item.type) out.push(`Type: ${typeHtml(item.type, index)}`, '')
    else out.push(`One of: ${item.values.map((v) => `\`${v}\``).join(', ')}`, '')
  } else {
    if (item.params.length) {
      out.push('**Parameters**', '')
      for (const p of item.params)
        out.push(entry(`\`${p.name}\`${p.optional ? ' (optional)' : ''}`, p.type, p.desc, index))
      out.push('')
    }
    if (item.returns.some((r) => r.desc)) {
      out.push('**Returns**', '')
      for (const r of item.returns)
        out.push(entry(r.name ? `\`${r.name}\`` : '', r.type, r.desc, index).replace(/^- {2}/, '- '))
      out.push('')
    } else if (item.returns.length) {
      const list = item.returns.map((r) => `${r.name ? `\`${r.name}\` ` : ''}${typeHtml(r.type, index)}`)
      out.push(`**Returns** ${list.join(', ')}`, '')
    }
    if (item.overloads.length) {
      out.push('**Also callable as**', '')
      for (const o of item.overloads) out.push(`- ${typeHtml(o, index)}`)
      out.push('')
    }
  }
  return out
}

export function renderPage(page: Page, index: Map<string, string>): string {
  const out: string[] = []
  const [head, ...rest] = page.items
  if (page.group === 'handles') {
    out.push(`# ${page.title}`, '', ...renderItem(head, '', index))
    for (const item of rest) out.push(...renderItem(item, '##', index))
  } else {
    out.push(`# ${page.title}`, '')
    if (page.intro) out.push(prose(page.intro, index), '')
    for (const item of page.items) out.push(...renderItem(item, '##', index))
  }
  return out.join('\n')
}

export interface SearchSection {
  anchor: string
  titles: string[]
  text: string
}

// The search index of one API page: the page itself and an entry per item, as the local search splits other pages.
export function searchSections(page: Page): SearchSection[] {
  const plain = (s: string) => s.replace(/`/g, '').replace(/\s+/g, ' ').trim()
  const describe = (item: Item) => {
    const parts = [item.desc]
    if (item.kind === 'class') parts.push(...item.fields.map((f) => `${f.name} ${f.type} ${f.desc}`))
    if (item.kind === 'alias') parts.push(item.type, ...item.values)
    if (item.kind === 'function') {
      parts.push(...item.params.map((p) => `${p.name} ${p.type} ${p.desc}`))
      parts.push(...item.returns.map((r) => `${r.type} ${r.name} ${r.desc}`), ...item.overloads)
    }
    return plain(parts.join(' '))
  }
  const [head, ...rest] = page.items
  const top = page.group === 'handles' ? describe(head) : plain(page.intro)
  const items = page.group === 'handles' ? rest : page.items
  return [
    { anchor: '', titles: [page.title], text: top },
    ...items.map((item) => ({ anchor: anchorOf(item), titles: [page.title, item.name], text: describe(item) })),
  ]
}
