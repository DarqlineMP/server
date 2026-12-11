//! The game's collision surfaces (ADR 0110), named in lower case after the game's own names; a surface's number is
//! its index. The catalog of what each does is docs/catalog/surfaces.md.

/// Every surface of the game, by number. The set is fixed: the game holds no others.
#[rustfmt::skip]
pub(crate) const SURFACES: [&str; 179] = [
    "default", "tarmac", "tarmac_fucked", "tarmac_reallyfucked", "pavement", "pavement_fucked", "gravel",
    "fucked_concrete", "painted_ground", "grass_short_lush", "grass_medium_lush", "grass_long_lush", "grass_short_dry",
    "grass_medium_dry", "grass_long_dry", "golfgrass_rough", "golfgrass_smooth", "steep_slidygrass", "steep_cliff",
    "flowerbed", "meadow", "wasteground", "woodlandground", "vegetation", "mud_wet", "mud_dry", "dirt", "dirttrack",
    "sand_deep", "sand_medium", "sand_compact", "sand_arid", "sand_more", "sand_beach", "concrete_beach", "rock_dry",
    "rock_wet", "rock_cliff", "water_riverbed", "water_shallow", "cornfield", "hedge", "wood_crates", "wood_solid",
    "wood_thin", "glass", "glass_windows_large", "glass_windows_small", "empty1", "empty2", "garage_door",
    "thick_metal_plate", "scaffold_pole", "lamp_post", "metal_gate", "metal_chain_fence", "girder", "fire_hydrant",
    "container", "news_vendor", "wheelbase", "cardboardbox", "ped", "car", "car_panel", "car_movingcomponent",
    "transparent_cloth", "rubber", "plastic", "transparent_stone", "wood_bench", "carpet", "floorboard", "stairswood",
    "p_sand", "p_sand_dense", "p_sand_arid", "p_sand_compact", "p_sand_rocky", "p_sandbeach", "p_grass_short",
    "p_grass_meadow", "p_grass_dry", "p_woodland", "p_wooddense", "p_roadside", "p_roadsidedes", "p_flowerbed",
    "p_wasteground", "p_concrete", "p_officedesk", "p_711shelf1", "p_711shelf2", "p_711shelf3", "p_restuaranttable",
    "p_bartable", "p_underwaterlush", "p_underwaterbarren", "p_underwatercoral", "p_underwaterdeep", "p_riverbed",
    "p_rubble", "p_bedroomfloor", "p_kirchenfloor", "p_livingrmfloor", "p_corridorfloor", "p_711floor",
    "p_fastfoodfloor", "p_skankyfloor", "p_mountain", "p_marsh", "p_bushy", "p_bushymix", "p_bushydry", "p_bushymid",
    "p_grassweeflowers", "p_grassdrytall", "p_grasslushtall", "p_grassgrnmix", "p_grassbrnmix", "p_grasslow",
    "p_grassrocky", "p_grasssmalltrees", "p_dirtrocky", "p_dirtweeds", "p_grassweeds", "p_riveredge", "p_poolside",
    "p_foreststumps", "p_foreststicks", "p_forrestleaves", "p_desertrocks", "p_forrestdry", "p_sparseflowers",
    "p_buildingsite", "p_docklands", "p_industrial", "p_industjetty", "p_concretelitter", "p_alleyrubish",
    "p_junkyardpiles", "p_junkyardgrnd", "p_dump", "p_cactusdense", "p_airportgrnd", "p_cornfield", "p_grasslight",
    "p_grasslighter", "p_grasslighter2", "p_grassmid1", "p_grassmid2", "p_grassdark", "p_grassdark2", "p_grassdirtmix",
    "p_riverbedstone", "p_riverbedshallow", "p_riverbedweeds", "p_seaweed", "door", "plasticbarrier", "parkgrass",
    "stairsstone", "stairsmetal", "stairscarpet", "floormetal", "floorconcrete", "bin_bag", "thin_metal_sheet",
    "metal_barrel", "plastic_cone", "plastic_dumpster", "metal_dumpster", "wood_picket_fence", "wood_slatted_fence",
    "wood_ranch_fence", "unbreakable_glass", "hay_bale", "gore", "railtrack",
];

/// The surface a collision has where nothing names another.
pub(crate) const DEFAULT: u8 = 0;

/// The number of the surface `name`, or None for a name the game does not have.
pub(crate) fn surface(name: &str) -> Option<u8> {
    // 179 surfaces: every index fits.
    SURFACES.iter().position(|s| *s == name).map(|i| i as u8)
}

/// Whether `number` is a surface of the game.
pub(crate) fn surface_ok(number: u8) -> bool {
    usize::from(number) < SURFACES.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_lower_case_unique_and_numbered_as_the_game() {
        for (i, name) in SURFACES.iter().enumerate() {
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "{name}"
            );
            assert_eq!(surface(name), Some(i as u8), "{name}");
        }
        assert_eq!(surface("wood_solid"), Some(43));
        assert_eq!(surface("railtrack"), Some(178));
        assert_eq!(surface("Wood_Solid"), None);
        assert!(surface_ok(178) && !surface_ok(179));
    }
}
