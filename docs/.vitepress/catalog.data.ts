import { readFileSync } from 'node:fs'

export interface CatalogEntry {
  kind: string
  // The id the API takes; for an animation, its place in the list, as the API takes it by block and name.
  id: number
  name: string
  // The name of the model's file in the game, where it is not the name shown.
  model?: string
  // The model, for an entry listed under another id: a weapon is listed under its weapon id.
  model_id?: number
  // The animation block (`lib`) of an animation, or of the walk a walking style plays.
  block?: string
  // The walk a walking style plays, in `block`.
  anim?: string
  // The theme an animation with a picture is shown under.
  group?: string
  // Absent for an animation listed by name only.
  file?: string
}

declare const data: CatalogEntry[]
export { data }

// The pictures and this list are rendered from the game by one tool, so a catalog page cannot name a model that has
// no picture.
export default {
  watch: ['../public/catalog/manifest.json'],
  load(files: string[]): CatalogEntry[] {
    return JSON.parse(readFileSync(files[0], 'utf8'))
  },
}
