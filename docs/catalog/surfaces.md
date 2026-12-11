# Surfaces

Every triangle, sphere and box of a collision has one of the game's 179 surfaces. A model's collision names them by
these names in `surfaces` of [`[models.<name>]`](../scripting/resources.md#models), and a collision file by their
numbers ([ADR 0110](../adr/0110-collision-surfaces-and-surface-properties.md)). The set is fixed: there are no others.
The names are the game's own, in lower case, misspellings included.

The table shows what each surface does in the game, as SA DE ships it, and the properties
[`dlmp.set_surface`](../scripting/resources.md#surface-properties) changes:

- **Rain**: how much the grip of tyres changes on the surface in full rain.
- **Adhesion**: how the surface slides against others: `rubber`, `hard`, `road`, `loose`, `sand` or `wet`.
- **Skidmarks**: the marks tyres leave on it: `normal`, `mud` or `sand`.
- **Bullet effect**: what a bullet throws up where it hits: `sparks`, `sand`, `wood` or `dust`. With `none` a bullet
  leaves no effect, hole or debris.
- **Shoot through**: bullets pass through it.
- **See through**: the camera passes through it.
- **Steep slope**: characters cannot jump up it.
- **Climbable**: characters can climb onto it.

A surface the map hardly uses suits a model that needs its own properties: the properties belong to the surface, so a
change to one reaches every collision of it, the map's included.

| Number | Name | Rain | Adhesion | Skidmarks | Bullet effect | Shoot through | See through | Steep slope | Climbable |
|---:|---|---:|---|---|---|---|---|---|---|
| 0 | `default` | −25 % | road | normal | sparks |  |  |  | yes |
| 1 | `tarmac` | −25 % | road | normal | sparks |  |  |  | yes |
| 2 | `tarmac_fucked` |  | road | normal | sparks |  |  |  | yes |
| 3 | `tarmac_reallyfucked` |  | road | normal | sparks |  |  |  | yes |
| 4 | `pavement` | −25 % | road | normal | sparks |  |  |  | yes |
| 5 | `pavement_fucked` |  | road | normal | sparks |  |  |  | yes |
| 6 | `gravel` |  | loose | normal | sparks |  |  |  | yes |
| 7 | `fucked_concrete` | −25 % | road | normal | sparks |  |  |  | yes |
| 8 | `painted_ground` |  | road | normal | sparks |  |  |  | yes |
| 9 | `grass_short_lush` | −40 % | loose | mud | sand |  |  |  | yes |
| 10 | `grass_medium_lush` | −40 % | loose | mud | sand |  |  |  | yes |
| 11 | `grass_long_lush` | −40 % | loose | mud | sand |  |  |  | yes |
| 12 | `grass_short_dry` | −40 % | loose | mud | sand |  |  |  | yes |
| 13 | `grass_medium_dry` | −40 % | loose | mud | sand |  |  |  | yes |
| 14 | `grass_long_dry` | −40 % | loose | mud | sand |  |  |  | yes |
| 15 | `golfgrass_rough` | −40 % | loose | mud | sand |  |  |  | yes |
| 16 | `golfgrass_smooth` | −40 % | loose | mud | sand |  |  |  | yes |
| 17 | `steep_slidygrass` | +40 % | loose | normal | sand |  |  | yes |  |
| 18 | `steep_cliff` | −40 % | loose | normal | sparks |  |  | yes |  |
| 19 | `flowerbed` | −40 % | loose | normal | sand |  |  |  | yes |
| 20 | `meadow` | −40 % | loose | normal | sand |  |  |  | yes |
| 21 | `wasteground` |  | road | normal | sand |  |  |  | yes |
| 22 | `woodlandground` |  | hard | normal | sand |  |  |  | yes |
| 23 | `vegetation` | −40 % | loose | normal | wood |  |  |  | yes |
| 24 | `mud_wet` | −25 % | sand | mud | sand |  |  |  | yes |
| 25 | `mud_dry` | −25 % | hard | mud | sand |  |  |  | yes |
| 26 | `dirt` |  | road | normal | sand |  |  |  | yes |
| 27 | `dirttrack` |  | road | normal | sand |  |  |  | yes |
| 28 | `sand_deep` | +50 % | sand | sand | sand |  |  |  | yes |
| 29 | `sand_medium` | +50 % | sand | sand | sand |  |  |  | yes |
| 30 | `sand_compact` | +50 % | road | sand | sand |  |  |  | yes |
| 31 | `sand_arid` | +50 % | sand | sand | sand |  |  |  | yes |
| 32 | `sand_more` | +50 % | sand | sand | sand |  |  |  | yes |
| 33 | `sand_beach` | +50 % | sand | sand | sand |  |  |  | yes |
| 34 | `concrete_beach` | −25 % | road | normal | sparks |  |  |  | yes |
| 35 | `rock_dry` |  | hard | normal | sparks |  |  |  | yes |
| 36 | `rock_wet` |  | hard | normal | sparks |  |  |  | yes |
| 37 | `rock_cliff` |  | hard | normal | sparks |  |  |  | yes |
| 38 | `water_riverbed` |  | wet | normal | sand |  |  |  | yes |
| 39 | `water_shallow` |  | wet | normal | sand |  |  |  | yes |
| 40 | `cornfield` |  | loose | normal | sand |  |  |  | yes |
| 41 | `hedge` |  | loose | normal | sand |  |  |  | yes |
| 42 | `wood_crates` | −25 % | road | normal | wood |  |  |  | yes |
| 43 | `wood_solid` | −25 % | road | normal | wood |  |  |  | yes |
| 44 | `wood_thin` |  | road | normal | wood |  |  |  | yes |
| 45 | `glass` | −40 % | hard | normal | sparks |  | yes |  |  |
| 46 | `glass_windows_large` |  | hard | normal | sparks |  | yes |  |  |
| 47 | `glass_windows_small` |  | hard | normal | sparks |  | yes |  |  |
| 48 | `empty1` |  | hard | normal | sparks |  |  |  | yes |
| 49 | `empty2` |  | hard | normal | sparks |  |  |  | yes |
| 50 | `garage_door` | −40 % | hard | normal | sparks |  |  |  |  |
| 51 | `thick_metal_plate` | −40 % | hard | normal | sparks |  |  |  | yes |
| 52 | `scaffold_pole` | −40 % | hard | normal | sparks | yes | yes |  |  |
| 53 | `lamp_post` | −40 % | hard | normal | sparks |  |  |  |  |
| 54 | `metal_gate` | −40 % | hard | normal | sparks |  |  |  | yes |
| 55 | `metal_chain_fence` | −40 % | hard | normal | sparks | yes | yes |  | yes |
| 56 | `girder` | −40 % | hard | normal | sparks |  |  |  | yes |
| 57 | `fire_hydrant` | −40 % | hard | normal | sparks |  |  |  |  |
| 58 | `container` | −40 % | hard | normal | sparks |  |  |  | yes |
| 59 | `news_vendor` | −40 % | hard | normal | sparks |  |  |  | yes |
| 60 | `wheelbase` | −40 % | rubber | normal | sparks |  |  |  |  |
| 61 | `cardboardbox` | −25 % | loose | normal | wood |  |  |  | yes |
| 62 | `ped` | −40 % | rubber | normal | sparks |  |  |  |  |
| 63 | `car` | −40 % | hard | normal | sparks |  |  |  | yes |
| 64 | `car_panel` | −40 % | hard | normal | sparks |  |  |  | yes |
| 65 | `car_movingcomponent` |  | hard | normal | sparks |  |  |  | yes |
| 66 | `transparent_cloth` | −25 % | hard | normal | sparks | yes | yes |  | yes |
| 67 | `rubber` | −40 % | rubber | normal | sparks |  |  |  | yes |
| 68 | `plastic` | −40 % | hard | normal | sparks |  |  |  | yes |
| 69 | `transparent_stone` | −25 % | hard | normal | sparks |  | yes |  | yes |
| 70 | `wood_bench` | −25 % | road | normal | wood |  |  |  |  |
| 71 | `carpet` | −25 % | hard | normal | dust |  |  |  | yes |
| 72 | `floorboard` | −25 % | hard | normal | wood |  |  |  | yes |
| 73 | `stairswood` |  | road | normal | wood |  |  |  | yes |
| 74 | `p_sand` |  | sand | sand | sand |  |  |  | yes |
| 75 | `p_sand_dense` |  | sand | sand | sand |  |  |  | yes |
| 76 | `p_sand_arid` |  | sand | sand | sand |  |  |  | yes |
| 77 | `p_sand_compact` |  | sand | sand | sand |  |  |  | yes |
| 78 | `p_sand_rocky` |  | sand | sand | sand |  |  |  | yes |
| 79 | `p_sandbeach` |  | sand | sand | sand |  |  |  | yes |
| 80 | `p_grass_short` |  | loose | mud | dust |  |  |  | yes |
| 81 | `p_grass_meadow` |  | loose | mud | dust |  |  |  | yes |
| 82 | `p_grass_dry` |  | loose | mud | dust |  |  |  | yes |
| 83 | `p_woodland` |  | loose | normal | dust |  |  |  | yes |
| 84 | `p_wooddense` |  | loose | normal | dust |  |  |  | yes |
| 85 | `p_roadside` |  | loose | normal | dust |  |  |  | yes |
| 86 | `p_roadsidedes` |  | loose | normal | dust |  |  |  | yes |
| 87 | `p_flowerbed` |  | loose | normal | dust |  |  |  | yes |
| 88 | `p_wasteground` |  | hard | normal | dust |  |  |  | yes |
| 89 | `p_concrete` |  | road | normal | sparks |  |  |  | yes |
| 90 | `p_officedesk` |  | road | normal | sparks |  |  |  | yes |
| 91 | `p_711shelf1` |  | road | normal | sparks |  |  |  | yes |
| 92 | `p_711shelf2` |  | road | normal | sparks |  |  |  | yes |
| 93 | `p_711shelf3` |  | road | normal | sparks |  |  |  | yes |
| 94 | `p_restuaranttable` |  | road | normal | sparks |  |  |  | yes |
| 95 | `p_bartable` |  | road | normal | wood |  |  |  | yes |
| 96 | `p_underwaterlush` |  | road | sand | sand |  |  |  | yes |
| 97 | `p_underwaterbarren` |  | road | sand | sand |  |  |  | yes |
| 98 | `p_underwatercoral` |  | road | sand | sand |  |  |  | yes |
| 99 | `p_underwaterdeep` |  | road | sand | sand |  |  |  | yes |
| 100 | `p_riverbed` |  | road | sand | sand |  |  |  | yes |
| 101 | `p_rubble` |  | road | normal | sparks |  |  |  | yes |
| 102 | `p_bedroomfloor` |  | road | normal | sparks |  |  |  | yes |
| 103 | `p_kirchenfloor` |  | road | normal | sparks |  |  |  | yes |
| 104 | `p_livingrmfloor` |  | road | normal | sparks |  |  |  | yes |
| 105 | `p_corridorfloor` |  | road | normal | sparks |  |  |  | yes |
| 106 | `p_711floor` |  | road | normal | sparks |  |  |  | yes |
| 107 | `p_fastfoodfloor` |  | road | normal | sparks |  |  |  | yes |
| 108 | `p_skankyfloor` |  | road | normal | sparks |  |  |  | yes |
| 109 | `p_mountain` |  | loose | normal | sparks |  |  |  | yes |
| 110 | `p_marsh` |  | loose | normal | sparks |  |  |  | yes |
| 111 | `p_bushy` |  | loose | normal | sparks |  |  |  | yes |
| 112 | `p_bushymix` |  | loose | normal | sparks |  |  |  | yes |
| 113 | `p_bushydry` |  | loose | normal | sparks |  |  |  | yes |
| 114 | `p_bushymid` |  | loose | normal | sparks |  |  |  | yes |
| 115 | `p_grassweeflowers` |  | loose | mud | dust |  |  |  | yes |
| 116 | `p_grassdrytall` |  | loose | mud | dust |  |  |  | yes |
| 117 | `p_grasslushtall` |  | loose | mud | dust |  |  |  | yes |
| 118 | `p_grassgrnmix` |  | loose | mud | dust |  |  |  | yes |
| 119 | `p_grassbrnmix` |  | loose | mud | dust |  |  |  | yes |
| 120 | `p_grasslow` |  | loose | mud | dust |  |  |  | yes |
| 121 | `p_grassrocky` |  | loose | mud | dust |  |  |  | yes |
| 122 | `p_grasssmalltrees` |  | loose | mud | dust |  |  |  | yes |
| 123 | `p_dirtrocky` |  | loose | mud | dust |  |  |  | yes |
| 124 | `p_dirtweeds` |  | loose | normal | dust |  |  |  | yes |
| 125 | `p_grassweeds` |  | loose | normal | dust |  |  |  | yes |
| 126 | `p_riveredge` |  | loose | normal | dust |  |  |  | yes |
| 127 | `p_poolside` |  | road | normal | dust |  |  |  | yes |
| 128 | `p_foreststumps` |  | loose | mud | dust |  |  |  | yes |
| 129 | `p_foreststicks` |  | loose | mud | dust |  |  |  | yes |
| 130 | `p_forrestleaves` |  | loose | mud | dust |  |  |  | yes |
| 131 | `p_desertrocks` |  | loose | sand | dust |  |  |  | yes |
| 132 | `p_forrestdry` |  | loose | mud | dust |  |  |  | yes |
| 133 | `p_sparseflowers` |  | road | normal | sand |  |  |  | yes |
| 134 | `p_buildingsite` |  | road | normal | sparks |  |  |  | yes |
| 135 | `p_docklands` |  | road | normal | sparks |  |  |  | yes |
| 136 | `p_industrial` |  | road | normal | sparks |  |  |  | yes |
| 137 | `p_industjetty` |  | road | normal | sparks |  |  |  | yes |
| 138 | `p_concretelitter` |  | road | normal | sparks |  |  |  | yes |
| 139 | `p_alleyrubish` |  | road | normal | sparks |  |  |  | yes |
| 140 | `p_junkyardpiles` |  | road | normal | sparks |  |  |  | yes |
| 141 | `p_junkyardgrnd` |  | road | normal | sparks |  |  |  | yes |
| 142 | `p_dump` |  | road | normal | sparks |  |  |  | yes |
| 143 | `p_cactusdense` |  | road | normal | sparks |  |  |  | yes |
| 144 | `p_airportgrnd` |  | road | normal | sparks |  |  |  | yes |
| 145 | `p_cornfield` | −40 % | loose | normal | sand |  |  |  | yes |
| 146 | `p_grasslight` | −40 % | loose | mud | dust |  |  |  | yes |
| 147 | `p_grasslighter` | −40 % | loose | mud | dust |  |  |  | yes |
| 148 | `p_grasslighter2` | −40 % | loose | mud | dust |  |  |  | yes |
| 149 | `p_grassmid1` | −40 % | loose | mud | dust |  |  |  | yes |
| 150 | `p_grassmid2` | −40 % | loose | mud | dust |  |  |  | yes |
| 151 | `p_grassdark` | −40 % | loose | mud | dust |  |  |  | yes |
| 152 | `p_grassdark2` | −40 % | loose | mud | dust |  |  |  | yes |
| 153 | `p_grassdirtmix` | −40 % | loose | mud | dust |  |  |  | yes |
| 154 | `p_riverbedstone` |  | loose | normal | sparks |  |  |  | yes |
| 155 | `p_riverbedshallow` |  | loose | normal | sparks |  |  |  | yes |
| 156 | `p_riverbedweeds` |  | loose | normal | sparks |  |  |  | yes |
| 157 | `p_seaweed` |  | road | normal | sparks |  |  |  | yes |
| 158 | `door` | −25 % | road | normal | wood |  |  |  |  |
| 159 | `plasticbarrier` | −25 % | road | normal | sparks |  |  |  | yes |
| 160 | `parkgrass` | −25 % | road | normal | sparks |  |  |  | yes |
| 161 | `stairsstone` |  | road | normal | sparks |  |  |  | yes |
| 162 | `stairsmetal` |  | road | normal | sparks |  |  |  | yes |
| 163 | `stairscarpet` |  | road | normal | wood |  |  |  | yes |
| 164 | `floormetal` |  | road | normal | sparks |  |  |  | yes |
| 165 | `floorconcrete` |  | road | normal | sparks |  |  |  | yes |
| 166 | `bin_bag` |  | road | normal | dust |  |  |  |  |
| 167 | `thin_metal_sheet` |  | road | normal | sparks |  |  |  | yes |
| 168 | `metal_barrel` |  | road | normal | sparks |  |  |  |  |
| 169 | `plastic_cone` |  | road | normal | dust |  |  |  |  |
| 170 | `plastic_dumpster` |  | road | normal | sparks |  |  |  |  |
| 171 | `metal_dumpster` |  | road | normal | sparks |  |  |  | yes |
| 172 | `wood_picket_fence` |  | road | normal | wood |  |  |  | yes |
| 173 | `wood_slatted_fence` |  | road | normal | wood |  |  |  | yes |
| 174 | `wood_ranch_fence` |  | road | normal | wood |  |  |  | yes |
| 175 | `unbreakable_glass` |  | road | normal | sparks |  |  |  |  |
| 176 | `hay_bale` |  | road | normal | dust |  |  |  | yes |
| 177 | `gore` |  | road | normal | sparks |  |  |  | yes |
| 178 | `railtrack` |  | road | normal | sparks |  |  |  | yes |
