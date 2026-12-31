# Weapons

The **weapon ID** in the corner is the value to pass to [`Player:give_weapon`](../../resources/.types/dlmp.lua#Player:give_weapon).
Use the **model ID** below the name to create a [pickup](../../resources/.types/dlmp.lua#dlmp.create_pickup)
or a [non-colliding object](../../resources/.types/dlmp.lua#dlmp.create_object).

[`dlmp.weapon_info`](../../resources/.types/dlmp.lua#dlmp.weapon_info) returns the weapon's name and slot.
Use [`dlmp.find_weapon`](../../resources/.types/dlmp.lua#dlmp.find_weapon) to look up a weapon by name.

<Catalog kind="weapon" />

## Other items

For these non-weapon pickups, pass the displayed model ID to `dlmp.create_pickup`.

<Catalog kind="item" />
