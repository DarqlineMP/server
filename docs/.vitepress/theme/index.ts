import { defineAsyncComponent } from 'vue'
import type { Theme } from 'vitepress'
import DefaultTheme from 'vitepress/theme'
import AnimationList from './AnimationList.vue'
import Catalog from './Catalog.vue'
import ThemeEditor from './ThemeEditor.vue'
import './brand.css'

export default {
  extends: DefaultTheme,
  enhanceApp({ app }) {
    app.component('Catalog', Catalog)
    app.component('AnimationList', AnimationList)
    app.component('ThemeEditor', ThemeEditor)
    // Loaded with the one page that shows it: the catalog of textures is large.
    app.component(
      'TextureList',
      defineAsyncComponent(() => import('./TextureList.vue')),
    )
  },
} satisfies Theme
