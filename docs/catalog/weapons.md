# Weapons

The weapons [`Player:give_weapon`](../../resources/.types/dlmp.lua#Player:give_weapon) accepts as `weapon`. Each entry
shows the weapon id in the corner and its model id under the name. To place the weapon as a pickup, pass the model id
as `model` to [`dlmp.create_pickup`](../../resources/.types/dlmp.lua#dlmp.create_pickup); to place it as an object
with no collision, to [`dlmp.create_object`](../../resources/.types/dlmp.lua#dlmp.create_object).
[`dlmp.weapon_info`](../../resources/.types/dlmp.lua#dlmp.weapon_info) gives the same names with the slot of each weapon, and
[`dlmp.find_weapon`](../../resources/.types/dlmp.lua#dlmp.find_weapon) finds a weapon by its name.

<Catalog kind="weapon" />

## Other items

Models a pickup can show that are not weapons. Their id is the model id.

<Catalog kind="item" />
