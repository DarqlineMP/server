import { existsSync, readdirSync, readFileSync } from 'node:fs'
import path from 'node:path'
import { defineConfig, type DefaultTheme } from 'vitepress'
import { DOCS_DIR, REPOSITORY, headingId, markdownRules } from './markdown'
import { parseStub, searchSections } from './stub'

const api = parseStub()

// A sidebar entry is titled by its page's first heading, so a title has one source.
function page(link: string): DefaultTheme.SidebarItem {
  const file = path.join(DOCS_DIR, link.endsWith('/') ? `${link}README.md` : `${link}.md`)
  const title = /^# (.+)$/m.exec(readFileSync(file, 'utf8'))?.[1]
  if (!title) throw new Error(`${file} has no title`)
  return { text: title.replace(/`/g, ''), link }
}

const decisions = readdirSync(path.join(DOCS_DIR, 'adr'))
  .filter((f) => /^\d{4}-.*\.md$/.test(f))
  .sort()
  .map((f) => page(`/adr/${f.replace(/\.md$/, '')}`))

const guide: DefaultTheme.SidebarItem[] = [
  { text: 'Get started', items: ['/start/', '/start/first-resource'].map(page) },
  {
    text: 'Server',
    items: ['/server/', '/server/configuration', '/server/roles', '/server/remote-console', '/server/listing'].map(
      page,
    ),
  },
  {
    text: 'Scripting',
    items: [
      '/scripting/',
      '/scripting/resources',
      '/scripting/elements',
      '/scripting/maps',
      '/scripting/events',
      '/scripting/errors-and-sandbox',
    ].map(page),
  },
  {
    text: 'Guides',
    items: [
      '/guides/chat-and-commands',
      '/guides/dialogs-and-hud',
      '/guides/views',
      '/guides/storage',
      '/guides/scenarios',
      '/guides/testing',
      '/guides/agents',
    ].map(page),
  },
  {
    text: 'Catalogs',
    link: '/catalog/',
    items: [
      '/catalog/vehicles',
      '/catalog/skins',
      '/catalog/weapons',
      '/catalog/clothing',
      '/catalog/walking-styles',
      '/catalog/sounds',
      '/catalog/animations',
      '/catalog/textures',
      '/catalog/surfaces',
    ].map(page),
  },
  {
    text: 'Migration',
    items: [
      '/migration/',
      '/migration/features',
      '/migration/samp',
      '/migration/mta',
      '/migration/example',
      '/migration/map-import',
      '/migration/model-import',
    ].map(page),
  },
]

const reference: DefaultTheme.SidebarItem[] = [
  { text: 'Overview', link: '/api/' },
  {
    text: 'The dlmp table',
    items: api.filter((p) => p.group === 'namespace').map((p) => ({ text: p.title, link: `/api/${p.slug}` })),
  },
  {
    text: 'Handles',
    items: api.filter((p) => p.group === 'handles').map((p) => ({ text: p.title, link: `/api/${p.slug}` })),
  },
]

const protocol: DefaultTheme.SidebarItem[] = [
  {
    text: 'Protocol',
    items: [
      '/protocol/',
      'connection',
      'player',
      'combat',
      'vehicles',
      'world',
      'ui',
      'resources',
      'editor',
      'control-channel',
      'voice',
    ]
      .map((p) => (p.startsWith('/') ? p : `/protocol/${p}`))
      .map(page),
  },
  { ...page('/adr/'), collapsed: true, items: decisions },
]

export default defineConfig({
  lang: 'en-US',
  title: 'DarqlineMP',
  // Page titles name the game as the project's site does, so search finds the docs by it.
  titleTemplate: ':title | DarqlineMP Docs, GTA San Andreas Definitive Edition multiplayer',
  description: 'How to host a DarqlineMP server and write game modes for it in Lua.',
  cleanUrls: true,
  // A folder's README.md is its index page, so the same files read well on GitHub.
  rewrites: { ':dir/README.md': ':dir/index.md' },
  sitemap: { hostname: 'https://docs.darqline.com' },
  // darqline.com has one, dark look; so has its documentation.
  appearance: 'force-dark',
  head: [
    ['link', { rel: 'icon', type: 'image/png', href: '/favicon.png' }],
    ['link', { rel: 'preload', href: '/fonts/exo2-regular.ttf', as: 'font', type: 'font/ttf', crossorigin: '' }],
    ['meta', { name: 'theme-color', content: '#04050b' }],
  ],
  markdown: { config: markdownRules, anchor: { slugify: headingId } },
  // The local search index is one chunk of about 600 kB that loads only when the search opens.
  vite: { build: { chunkSizeWarningLimit: 1024 } },
  themeConfig: {
    logo: { src: '/images/logo.png', alt: 'DarqlineMP' },
    siteTitle: false,
    nav: [
      { text: 'Get started', link: '/start/', activeMatch: '^/(start|server|scripting|guides|catalog|migration)/' },
      { text: 'Lua API', link: '/api/', activeMatch: '^/api/' },
      { text: 'Theme editor', link: '/theme-editor', activeMatch: '^/theme-editor' },
      { text: 'Protocol', link: '/protocol/', activeMatch: '^/(protocol|adr)/' },
    ],
    sidebar: {
      '/start/': guide,
      '/server/': guide,
      '/scripting/': guide,
      '/guides/': guide,
      '/catalog/': guide,
      '/migration/': guide,
      '/api/': reference,
      '/protocol/': protocol,
      '/adr/': protocol,
    },
    outline: { level: [2, 3] },
    search: {
      provider: 'local',
      options: {
        miniSearch: {
          // The local search reads each page's file, and the API pages have none: they come from the stub, so their
          // entries do too. For every other page this returns nothing, and the search splits the page itself.
          _splitIntoSections(file) {
            const slug = /^api\/([\w-]+)\.md$/.exec(path.relative(DOCS_DIR, file).split(path.sep).join('/'))?.[1]
            const page = slug && !existsSync(file) ? api.find((p) => p.slug === slug) : undefined
            return page ? searchSections(page) : (undefined as unknown as never[])
          },
        },
      },
    },
    socialLinks: [{ icon: 'github', link: REPOSITORY }],
    footer: {
      message:
        'Documentation licensed under CC BY 4.0. DarqlineMP is not affiliated with Rockstar Games or Take-Two Interactive. ' +
        'Grand Theft Auto is a trademark of Take-Two Interactive Software, Inc.',
      copyright: 'Copyright 2026 darkstussy and DarqlineMP contributors',
    },
  },
})
