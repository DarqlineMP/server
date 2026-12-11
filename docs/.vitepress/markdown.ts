// Markdown rules that let the pages stay readable on GitHub and still build into the site: links to README.md files and
// to repository files outside docs/, and code imported from the shipped resources by region.

import { existsSync, readFileSync, statSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import type { MarkdownRenderer } from 'vitepress'
import { STUB_PATH, indexOf, parseStub } from './stub'

export const DOCS_DIR = fileURLToPath(new URL('..', import.meta.url))
const REPO_DIR = path.resolve(DOCS_DIR, '..')
export const REPOSITORY = 'https://github.com/DarqlineMP/server'

const sourceOf = (env: { realPath?: string; path?: string }) => {
  const file = env.realPath ?? env.path
  if (!file) throw new Error('a Markdown page without a source path')
  return file
}

// A relative link to a README.md points at its folder's page (README.md is that folder's index on the site). A link to
// the type stub with an API name as its fragment (`dlmp.lua#Player:spawn`) points at that entry of the API reference,
// so the same link works on GitHub. A link to anything else that is not a page, such as a resource or a protocol
// example, points at the file in the repository.
function rewriteLinks(md: MarkdownRenderer) {
  const api = indexOf(parseStub())
  md.core.ruler.after('inline', 'darqlinemp-links', (state) => {
    // VitePress also parses bare titles without a page; they hold no links to rewrite.
    if (!state.env?.realPath && !state.env?.path) return
    const source = sourceOf(state.env)
    for (const block of state.tokens) {
      for (const token of block.children ?? []) {
        if (token.type !== 'link_open') continue
        const href = token.attrGet('href') ?? ''
        if (!href || /^[a-z][a-z0-9+.-]*:|^[#/]/i.test(href)) continue
        const [target, hash] = href.split(/(?=#)/)
        const file = path.resolve(path.dirname(source), target)
        // Markdown outside docs/, such as a resource's README.md, is no page: it links to the repository below.
        const page = !path.relative(DOCS_DIR, file).startsWith('..')
        if (page && /(^|\/)README\.md$/.test(target)) {
          token.attrSet('href', target.replace(/README\.md$/, 'index.md') + (hash ?? ''))
          continue
        }
        if (page && target.endsWith('.md')) continue
        if (!existsSync(file)) throw new Error(`${source}: broken link ${href}`)
        if (hash && path.relative(file, STUB_PATH) === '') {
          const url = api.get(decodeURIComponent(hash.slice(1)))
          if (!url) throw new Error(`${source}: ${href} names nothing in the API reference`)
          token.attrSet('href', url)
          continue
        }
        const repoPath = path.relative(REPO_DIR, file).split(path.sep).join('/')
        if (repoPath.startsWith('..')) throw new Error(`${source}: ${href} leaves the repository`)
        const kind = statSync(file).isDirectory() ? 'tree' : 'blob'
        token.attrSet('href', `${REPOSITORY}/${kind}/main/${repoPath}${hash ?? ''}`)
      }
    }
  })
}

// `<<< path#name` takes the lines between `-- #region name` and `-- #endregion name` of a Lua file (or `# #region` of a
// TOML one). VitePress alone knows no Lua markers and would import the whole file when a region is missing; here a
// missing file or region fails the build, so a page never shows code its resource no longer has.
function strictSnippets(md: MarkdownRenderer) {
  const fence = md.renderer.rules.fence!
  md.renderer.rules.fence = (tokens, idx, options, env, self) => {
    const token = tokens[idx] as (typeof tokens)[number] & { src?: [string, string] }
    if (token.src) {
      const [file, region] = token.src
      if (!existsSync(file) || !statSync(file).isFile()) throw new Error(`${sourceOf(env)}: no snippet file ${file}`)
      ;(env.includes ??= []).push(file)
      let lines = readFileSync(file, 'utf8').replace(/\r\n/g, '\n').replace(/\n$/, '').split('\n')
      if (region) {
        const marker = (kind: string) => new RegExp(`^\\s*(?:--|#) #${kind} ${region}\\s*$`)
        const start = lines.findIndex((l) => marker('region').test(l))
        const end = lines.findIndex((l, i) => i > start && marker('endregion').test(l))
        if (start < 0 || end < 0) throw new Error(`${sourceOf(env)}: no region ${region} in ${file}`)
        lines = lines.slice(start + 1, end).filter((l) => !/^\s*(?:--|#) #(?:end)?region /.test(l))
        const indent = Math.min(...lines.filter((l) => l.trim()).map((l) => /^ */.exec(l)![0].length))
        lines = lines.map((l) => l.slice(indent))
      }
      token.content = lines.join('\n') + '\n'
      token.src = undefined
    }
    return fence(tokens, idx, options, env, self)
  }
}

// The id of a heading as GitHub gives it, so `#replacing-the-games-models` and `#givehealth-0x17--givearmor-0x18` work
// both there and on the site: punctuation other than `-` and `_` is dropped and every space becomes `-`. VitePress's own
// rule turns punctuation into `-` and merges repeated ones.
export const headingId = (title: string) =>
  title
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc} -]/gu, '')
    .replace(/ /g, '-')

export function markdownRules(md: MarkdownRenderer) {
  rewriteLinks(md)
  strictSnippets(md)
}
