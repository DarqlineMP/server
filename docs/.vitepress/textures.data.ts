import { readFileSync } from 'node:fs'

// A texture a game model draws: its name and its width and height in pixels.
export type Texture = [name: string, width: number, height: number]
// A game model a resource may retexture: its id, the name of the model drawn and the textures it draws.
export type ModelTextures = [id: number, name: string, textures: Texture[]]

declare const data: ModelTextures[]
export { data }

// The server's own catalog, so the page lists what `dlmp.model_textures` returns.
export default {
  watch: ['../../src/model_textures.txt'],
  load(files: string[]): ModelTextures[] {
    return readFileSync(files[0], 'utf8')
      .split('\n')
      .filter((line) => line && !line.startsWith('#'))
      .map((line) => {
        const [id, name, ...textures] = line.split(' ')
        return [
          Number(id),
          name,
          textures.map((word): Texture => {
            const [texture, size] = word.split(':')
            const [width, height] = size.split('x').map(Number)
            return [texture, width, height]
          }),
        ]
      })
  },
}
