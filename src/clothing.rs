//! The clothing of the player character (skin 0, ADR 0086): its body slots, the game's catalog of items and the default
//! outfit. An item travels as its number: a game item's is its place in `CATALOG` plus one, a resource item's is given
//! by the registry from `FIRST_RESOURCE_ITEM`. See docs/catalog/clothing.md.

use crate::protocol::CLOTHING_SLOTS;

/// A player's or an actor's item per slot, 0 for an empty slot.
pub(crate) type Outfit = [u16; CLOTHING_SLOTS];

/// The slots by number, as Lua names them.
pub(crate) const SLOT_NAMES: [&str; CLOTHING_SLOTS] = [
    "torso",
    "hair",
    "legs",
    "shoes",
    "tattoo_left_upper_arm",
    "tattoo_left_lower_arm",
    "tattoo_right_upper_arm",
    "tattoo_right_lower_arm",
    "tattoo_back",
    "tattoo_left_chest",
    "tattoo_right_chest",
    "tattoo_stomach",
    "tattoo_lower_back",
    "necklace",
    "watch",
    "glasses",
    "hat",
];

/// The game's items, each named by its look, with its slot. Append only: an item's number is its place plus one, the
/// same on every client.
const CATALOG: &[(&str, u8)] = &[
    ("player_torso", 0),
    ("vestblack", 0),
    ("vest", 0),
    ("tshirt2horiz", 0),
    ("tshirtwhite", 0),
    ("tshirtilovels", 0),
    ("tshirtblunts", 0),
    ("shirtbplaid", 0),
    ("shirtbcheck", 0),
    ("field", 0),
    ("tshirterisyell", 0),
    ("tshirterisorn", 0),
    ("trackytop2eris", 0),
    ("bbjackrim", 0),
    ("bballjackrstar", 0),
    ("baskballdrib", 0),
    ("baskballrim", 0),
    ("sixtyniners", 0),
    ("bandits", 0),
    ("tshirtprored", 0),
    ("tshirtproblk", 0),
    ("trackytop1pro", 0),
    ("hockeytop", 0),
    ("tshirtheatwht", 0),
    ("tshirtbobomonk", 0),
    ("tshirtbobored", 0),
    ("tshirtbase5", 0),
    ("tshirtsuburb", 0),
    ("hoodyamerc", 0),
    ("hoodyabase5", 0),
    ("hoodyarockstar", 0),
    ("wcoatblue", 0),
    ("coach", 0),
    ("coachsemi", 0),
    ("sweatrstar", 0),
    ("hoodyablue", 0),
    ("hoodyablack", 0),
    ("hoodyagreen", 0),
    ("sleevtbrown", 0),
    ("shirtablue", 0),
    ("shirtayellow", 0),
    ("shirtagrey", 0),
    ("shirtbgang", 0),
    ("tshirtzipcrm", 0),
    ("tshirtzipgry", 0),
    ("denimfade", 0),
    ("bowling", 0),
    ("hoodjackbeige", 0),
    ("baskballloc", 0),
    ("tshirtlocgrey", 0),
    ("tshirtmaddgrey", 0),
    ("tshirtmaddgrn", 0),
    ("suit1grey", 0),
    ("suit1blk", 0),
    ("leather", 0),
    ("painter", 0),
    ("hawaiiwht", 0),
    ("hawaiired", 0),
    ("suit1red", 0),
    ("suit1blue", 0),
    ("suit1yellow", 0),
    ("suit2grn", 0),
    ("tuxedo", 0),
    ("suit1gang", 0),
    ("letter", 0),
    ("valet", 0),
    ("croupier", 0),
    ("medic", 0),
    ("player_face", 1),
    ("hairblond", 1),
    ("hairred", 1),
    ("hairblue", 1),
    ("hairgreen", 1),
    ("hairpink", 1),
    ("bald", 1),
    ("baldbeard", 1),
    ("baldtash", 1),
    ("baldgoatee", 1),
    ("highfade", 1),
    ("highafro", 1),
    ("wedge", 1),
    ("slope", 1),
    ("jhericurl", 1),
    ("cornrows", 1),
    ("cornrowsb", 1),
    ("tramline", 1),
    ("groovecut", 1),
    ("mohawk", 1),
    ("mohawkblond", 1),
    ("mohawkpink", 1),
    ("mohawkbeard", 1),
    ("afro", 1),
    ("afrotash", 1),
    ("afrobeard", 1),
    ("afroblond", 1),
    ("flattop", 1),
    ("elvishair", 1),
    ("beard", 1),
    ("tash", 1),
    ("goatee", 1),
    ("afrogoatee", 1),
    ("balaclava", 1),
    ("player_legs", 2),
    ("worktrcamogrn", 2),
    ("worktrcamogry", 2),
    ("worktrgrey", 2),
    ("worktrkhaki", 2),
    ("tracktr", 2),
    ("tracktreris", 2),
    ("jeansdenim", 2),
    ("legsblack", 2),
    ("legsheart", 2),
    ("biegetr", 2),
    ("tracktrpro", 2),
    ("tracktrwhstr", 2),
    ("tracktrblue", 2),
    ("tracktrgang", 2),
    ("bbshortwht", 2),
    ("boxshort", 2),
    ("bbshortred", 2),
    ("shellsuittr", 2),
    ("shortsgrey", 2),
    ("shortskhaki", 2),
    ("chongergrey", 2),
    ("chongergang", 2),
    ("chongerred", 2),
    ("chongerblue", 2),
    ("shortsgang", 2),
    ("denimsgang", 2),
    ("denimsred", 2),
    ("chinosbiege", 2),
    ("chinoskhaki", 2),
    ("cutoffchinos", 2),
    ("cutoffchinosblue", 2),
    ("chinosblack", 2),
    ("chinosblue", 2),
    ("leathertr", 2),
    ("leathertrchaps", 2),
    ("suit1trgrey", 2),
    ("suit1trblk", 2),
    ("cutoffdenims", 2),
    ("suit1trred", 2),
    ("suit1trblue", 2),
    ("suit1tryellow", 2),
    ("suit1trgreen", 2),
    ("suit1trgang", 2),
    ("gimpleg", 2),
    ("countrytr", 2),
    ("policetr", 2),
    ("pimptr", 2),
    ("garageleg", 2),
    ("medictr", 2),
    ("foot", 3),
    ("cowboyboot2", 3),
    ("bask2semi", 3),
    ("bask1eris", 3),
    ("sneakerbincgang", 3),
    ("sneakerbincblu", 3),
    ("sneakerbincblk", 3),
    ("sandal", 3),
    ("sandalsock", 3),
    ("flipflop", 3),
    ("hitop", 3),
    ("convproblk", 3),
    ("convproblu", 3),
    ("convprogrn", 3),
    ("sneakerprored", 3),
    ("sneakerproblu", 3),
    ("sneakerprowht", 3),
    ("bask1prowht", 3),
    ("bask1problk", 3),
    ("boxingshoe", 3),
    ("convheatblk", 3),
    ("convheatred", 3),
    ("convheatorn", 3),
    ("sneakerheatwht", 3),
    ("sneakerheatgry", 3),
    ("sneakerheatblk", 3),
    ("bask2heatwht", 3),
    ("bask2heatband", 3),
    ("timbergrey", 3),
    ("timberred", 3),
    ("timberfawn", 3),
    ("timberhike", 3),
    ("cowboyboot", 3),
    ("biker", 3),
    ("snakeskin", 3),
    ("shoedressblk", 3),
    ("shoedressbrn", 3),
    ("shoespatz", 3),
    ("4weed", 4),
    ("4rip", 4),
    ("4spider", 4),
    ("5gun", 5),
    ("5cross", 5),
    ("5cross2", 5),
    ("5cross3", 5),
    ("6aztec", 6),
    ("6crown", 6),
    ("6clown", 6),
    ("6africa", 6),
    ("7cross", 7),
    ("7cross2", 7),
    ("7cross3", 7),
    ("7mary", 7),
    ("8sa", 8),
    ("8sa2", 8),
    ("8sa3", 8),
    ("8westside", 8),
    ("8santos", 8),
    ("8poker", 8),
    ("8gun", 8),
    ("9crown", 9),
    ("9gun", 9),
    ("9gun2", 9),
    ("9homeboy", 9),
    ("9bullet", 9),
    ("9rasta", 9),
    ("10ls", 10),
    ("10ls2", 10),
    ("10ls3", 10),
    ("10ls4", 10),
    ("10ls5", 10),
    ("10og", 10),
    ("10weed", 10),
    ("11grove", 11),
    ("11grove2", 11),
    ("11grove3", 11),
    ("11dice", 11),
    ("11dice2", 11),
    ("11jail", 11),
    ("11godsgift", 11),
    ("12angels", 12),
    ("12mayabird", 12),
    ("12dagger", 12),
    ("12bandit", 12),
    ("12cross7", 12),
    ("12mayaface", 12),
    ("necksaints", 13),
    ("necksilver", 13),
    ("neckgold", 13),
    ("neckropes", 13),
    ("neckropeg", 13),
    ("watchpink", 14),
    ("watchyellow", 14),
    ("watchpro", 14),
    ("watchpro2", 14),
    ("watchsub1", 14),
    ("watchsub2", 14),
    ("watchzip1", 14),
    ("watchzip2", 14),
    ("watchgno", 14),
    ("watchgno2", 14),
    ("watchcro", 14),
    ("watchcro2", 14),
    ("groucho", 15),
    ("zorro", 15),
    ("eyepatch", 15),
    ("glasses01", 15),
    ("glasses04", 15),
    ("bandred3", 15),
    ("bandblue3", 15),
    ("bandgang3", 15),
    ("bandblack3", 15),
    ("glasses01dark", 15),
    ("glasses04dark", 15),
    ("glasses03", 15),
    ("glasses03red", 15),
    ("glasses03blue", 15),
    ("glasses03dark", 15),
    ("bandred", 16),
    ("bandblue", 16),
    ("bandgang", 16),
    ("bandblack", 16),
    ("bandred2", 16),
    ("bandblue2", 16),
    ("bandblack2", 16),
    ("bandgang2", 16),
    ("capknitgrn", 16),
    ("captruck", 16),
    ("cowboy", 16),
    ("hattiger", 16),
    ("helmet", 16),
    ("moto", 16),
    ("boxingcap", 16),
    ("hockey", 16),
    ("capgang", 16),
    ("capgangback", 16),
    ("capgangside", 16),
    ("capgangover", 16),
    ("capgangup", 16),
    ("bikerhelmet", 16),
    ("capred", 16),
    ("capredback", 16),
    ("capredside", 16),
    ("capredover", 16),
    ("capredup", 16),
    ("capblue", 16),
    ("capblueback", 16),
    ("capblueside", 16),
    ("capblueover", 16),
    ("capblueup", 16),
    ("skullyblk", 16),
    ("skullygrn", 16),
    ("hatmancblk", 16),
    ("hatmancplaid", 16),
    ("capzip", 16),
    ("capzipback", 16),
    ("capzipside", 16),
    ("capzipover", 16),
    ("capzipup", 16),
    ("beretred", 16),
    ("beretblk", 16),
    ("capblk", 16),
    ("capblkback", 16),
    ("capblkside", 16),
    ("capblkover", 16),
    ("capblkup", 16),
    ("trilbydrk", 16),
    ("trilbylght", 16),
    ("bowler", 16),
    ("bowlerred", 16),
    ("bowlerblue", 16),
    ("bowleryellow", 16),
    ("boater", 16),
    ("bowlergang", 16),
    ("boaterblk", 16),
];

const TORSO: usize = 0;
const HAIR: usize = 1;
const LEGS: usize = 2;
const SHOES: usize = 3;

/// The number of the game item `name`.
pub(crate) fn game_item(name: &str) -> Option<u16> {
    CATALOG.iter().position(|&(n, _)| n == name).map(|i| (i + 1) as u16)
}

/// The name and the slot of game item `item`.
pub(crate) fn game_item_entry(item: u16) -> Option<(&'static str, u8)> {
    usize::from(item).checked_sub(1).and_then(|i| CATALOG.get(i)).copied()
}

/// The highest game item number.
#[cfg(test)]
const fn game_item_count() -> u16 {
    CATALOG.len() as u16
}

pub(crate) fn slot_number(name: &str) -> Option<u8> {
    SLOT_NAMES.iter().position(|&s| s == name).map(|i| i as u8)
}

fn item(name: &str) -> u16 {
    game_item(name).expect("a game item of the catalog")
}

/// The outfit of a player or an actor until a resource changes it: the white vest, the default haircut, denim jeans and
/// black sneakers.
pub(crate) fn default_outfit() -> Outfit {
    let mut outfit = [0; CLOTHING_SLOTS];
    outfit[TORSO] = item("vest");
    outfit[HAIR] = item("player_face");
    outfit[LEGS] = item("jeansdenim");
    outfit[SHOES] = item("sneakerbincblk");
    outfit
}

/// What `slot` holds when nothing else is put on it: the default outfit's item, or none.
pub(crate) fn default_item(slot: u8) -> u16 {
    default_outfit()[usize::from(slot)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::FIRST_RESOURCE_ITEM;

    #[test]
    fn names_are_unique_and_slots_valid() {
        for (i, &(name, slot)) in CATALOG.iter().enumerate() {
            assert!(usize::from(slot) < CLOTHING_SLOTS, "{name}");
            assert!(CATALOG[..i].iter().all(|&(n, _)| n != name), "{name} twice");
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "{name}"
            );
        }
        assert!(game_item_count() < FIRST_RESOURCE_ITEM);
    }

    #[test]
    fn default_outfit_dresses_the_four_body_slots() {
        let outfit = default_outfit();
        for (slot, &item) in outfit.iter().enumerate() {
            match game_item_entry(item) {
                Some((_, s)) => assert_eq!(usize::from(s), slot),
                None => assert!(slot > SHOES && item == 0),
            }
        }
        assert_eq!(game_item_entry(outfit[TORSO]), Some(("vest", 0)));
    }
}
