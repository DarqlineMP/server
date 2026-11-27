import { indexOf, parseStub, renderPage } from '../.vitepress/stub'

// One page per section and per handle class of the stub; the stub is the content, nothing is copied here.
export default {
  watch: ['../../resources/.types/dlmp.lua'],
  paths() {
    const pages = parseStub()
    const index = indexOf(pages)
    return pages.map((page) => ({ params: { page: page.slug }, content: renderPage(page, index) }))
  },
}
