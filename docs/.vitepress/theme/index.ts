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
  },
} satisfies Theme
