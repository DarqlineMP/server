# Catalogs

Many functions take a vehicle, a character, a weapon or a movement by its id or name. These pages show what each one
looks like:

| Page | Ids for |
|---|---|
| [Vehicles](vehicles.md) | `model` of [`dlmp.create_vehicle`](../../resources/.types/dlmp.lua#dlmp.create_vehicle) |
| [Skins](skins.md) | `model` of [`Player:set_skin`](../../resources/.types/dlmp.lua#Player:set_skin) |
| [Weapons](weapons.md) | `weapon` of [`Player:give_weapon`](../../resources/.types/dlmp.lua#Player:give_weapon), and the models of [`dlmp.create_pickup`](../../resources/.types/dlmp.lua#dlmp.create_pickup) |
| [Clothing](clothing.md) | `item` of [`Player:wear_clothes`](../../resources/.types/dlmp.lua#Player:wear_clothes), by body slot |
| [Walking styles](walking-styles.md) | `style` of [`Player:set_walking_style`](../../resources/.types/dlmp.lua#Player:set_walking_style) |
| [Sounds](sounds.md) | `sound` of [`Player:play_sound`](../../resources/.types/dlmp.lua#Player:play_sound) |
| [Animations](animations.md) | `lib` and `name` of [`Player:apply_animation`](../../resources/.types/dlmp.lua#Player:apply_animation) |
| [Surfaces](surfaces.md) | `surfaces` of [`[models.<name>]`](../scripting/resources.md#models): what a collision is made of |
| [Textures](textures.md) | `texture` of [`[textures]`](../scripting/resources.md#retexturing-the-games-models) and of `set_texture`, by model, with each texture's size |

Every picture is rendered in the game itself, one model at a time. Click an entry to copy its id, or the block and
name of an animation. The sounds, the clothing and the surfaces are listed as tables, the textures as a list to filter.
