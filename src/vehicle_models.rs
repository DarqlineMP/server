//! Per-model vehicle data the server needs to validate vehicle requests.

use std::time::Duration;

use crate::vehicles::VehicleVariant;
use crate::weapons;

/// Marks a model the server does not spawn: train carriages, which come with their engine.
const NO: u8 = u8::MAX;
/// Marks a trailer: spawned, but it has no seats at all (not even a driver's).
const TR: u8 = u8::MAX - 1;

/// Passenger seats (excluding the driver) per vehicle model `400..=611`, measured on the target game build.
/// Indexed by `model - 400`.
const PASSENGER_SEATS: [u8; 212] = [
    3, 1, 1, 1, 3, 3, 0, 1, 1, 3, // 400
    1, 1, 1, 3, 1, 1, 3, 1, 3, 1, // 410
    3, 3, 1, 1, 1, 0, 3, 3, 3, 1, // 420
    0, 8, 0, 1, 1, TR, 1, 8, 3, 1, // 430
    3, 0, 1, 1, 1, 3, 0, 1, 0, 5, // 440
    TR, 1, 0, 0, 0, 1, 1, 1, 3, 3, // 450
    1, 1, 1, 1, 1, 1, 3, 3, 1, 1, // 460
    3, 1, 0, 0, 1, 1, 0, 1, 1, 3, // 470
    1, 0, 3, 2, 0, 0, 0, 3, 1, 1, // 480
    3, 1, 3, 0, 1, 1, 1, 3, 3, 1, // 490
    1, 1, 1, 1, 1, 1, 1, 3, 1, 0, // 500
    0, 1, 0, 0, 1, 1, 3, 1, 1, 0, // 510
    0, 1, 1, 1, 1, 1, 1, 1, 1, 3, // 520
    0, 0, 0, 1, 1, 1, 1, 5, 5, 0, // 530
    3, 1, 1, 1, 1, 1, 3, 3, 1, 1, // 540
    3, 3, 1, 0, 1, 1, 1, 1, 1, 1, // 550
    3, 3, 1, 1, 0, 1, 3, 3, 0, NO, // 560
    NO, 0, 0, 1, 0, 1, 1, 1, 1, 3, // 570
    3, 1, 3, 0, TR, 3, 1, 1, 1, 1, // 580
    NO, TR, 1, 1, 1, 0, 3, 3, 3, 1, // 590
    1, 1, 1, 1, 3, 1, TR, TR, TR, 3, // 600
    TR, TR, // 610
];

fn seat_entry(model: u16) -> Option<u8> {
    let idx = usize::from(model.checked_sub(400)?);
    PASSENGER_SEATS.get(idx).copied().filter(|&n| n != NO)
}

/// Whether `model` is one of the game's vehicle models, `400..=611`.
pub(crate) fn is_vehicle_model(model: u16) -> bool {
    (400..=611).contains(&model)
}

/// The name players know each vehicle model `400..=611` by. The vehicle catalog of the SDK docs shows the same names
/// (a test compares them).
const NAMES: [(u16, &str); 212] = [
    (400, "Landstalker"),
    (401, "Bravura"),
    (402, "Buffalo"),
    (403, "Linerunner"),
    (404, "Perennial"),
    (405, "Sentinel"),
    (406, "Dumper"),
    (407, "Fire Truck"),
    (408, "Trashmaster"),
    (409, "Stretch"),
    (410, "Manana"),
    (411, "Infernus"),
    (412, "Voodoo"),
    (413, "Pony"),
    (414, "Mule"),
    (415, "Cheetah"),
    (416, "Ambulance"),
    (417, "Leviathan"),
    (418, "Moonbeam"),
    (419, "Esperanto"),
    (420, "Taxi"),
    (421, "Washington"),
    (422, "Bobcat"),
    (423, "Mr. Whoopee"),
    (424, "BF Injection"),
    (425, "Hunter"),
    (426, "Premier"),
    (427, "Enforcer"),
    (428, "Securicar"),
    (429, "Banshee"),
    (430, "Predator"),
    (431, "Bus"),
    (432, "Rhino"),
    (433, "Barracks"),
    (434, "Hotknife"),
    (435, "Trailer 1"),
    (436, "Previon"),
    (437, "Coach"),
    (438, "Cabbie"),
    (439, "Stallion"),
    (440, "Rumpo"),
    (441, "RC Bandit"),
    (442, "Romero"),
    (443, "Packer"),
    (444, "Monster 1"),
    (445, "Admiral"),
    (446, "Squalo"),
    (447, "Seasparrow"),
    (448, "Pizzaboy"),
    (449, "Tram"),
    (450, "Trailer 2"),
    (451, "Turismo"),
    (452, "Speeder"),
    (453, "Reefer"),
    (454, "Tropic"),
    (455, "Flatbed"),
    (456, "Yankee"),
    (457, "Caddy"),
    (458, "Solair"),
    (459, "Berkley's RC Van"),
    (460, "Skimmer"),
    (461, "PCJ-600"),
    (462, "Faggio"),
    (463, "Freeway"),
    (464, "RC Baron"),
    (465, "RC Raider"),
    (466, "Glendale"),
    (467, "Oceanic"),
    (468, "Sanchez"),
    (469, "Sparrow"),
    (470, "Patriot"),
    (471, "Quadbike"),
    (472, "Coastguard"),
    (473, "Dinghy"),
    (474, "Hermes"),
    (475, "Sabre"),
    (476, "Rustler"),
    (477, "ZR-350"),
    (478, "Walton"),
    (479, "Regina"),
    (480, "Comet"),
    (481, "BMX"),
    (482, "Burrito"),
    (483, "Camper"),
    (484, "Marquis"),
    (485, "Baggage"),
    (486, "Dozer"),
    (487, "Maverick"),
    (488, "News Chopper"),
    (489, "Rancher"),
    (490, "FBI Rancher"),
    (491, "Virgo"),
    (492, "Greenwood"),
    (493, "Jetmax"),
    (494, "Hotring Racer"),
    (495, "Sandking"),
    (496, "Blista Compact"),
    (497, "Police Maverick"),
    (498, "Boxville"),
    (499, "Benson"),
    (500, "Mesa"),
    (501, "RC Goblin"),
    (502, "Hotring Racer 2"),
    (503, "Hotring Racer 3"),
    (504, "Bloodring Banger"),
    (505, "Rancher Lure"),
    (506, "Super GT"),
    (507, "Elegant"),
    (508, "Journey"),
    (509, "Bike"),
    (510, "Mountain Bike"),
    (511, "Beagle"),
    (512, "Cropduster"),
    (513, "Stuntplane"),
    (514, "Tanker"),
    (515, "Roadtrain"),
    (516, "Nebula"),
    (517, "Majestic"),
    (518, "Buccaneer"),
    (519, "Shamal"),
    (520, "Hydra"),
    (521, "FCR-900"),
    (522, "NRG-500"),
    (523, "HPV1000"),
    (524, "Cement Truck"),
    (525, "Towtruck"),
    (526, "Fortune"),
    (527, "Cadrona"),
    (528, "FBI Truck"),
    (529, "Willard"),
    (530, "Forklift"),
    (531, "Tractor"),
    (532, "Combine Harvester"),
    (533, "Feltzer"),
    (534, "Remington"),
    (535, "Slamvan"),
    (536, "Blade"),
    (537, "Freight"),
    (538, "Streak"),
    (539, "Vortex"),
    (540, "Vincent"),
    (541, "Bullet"),
    (542, "Clover"),
    (543, "Sadler"),
    (544, "Fire Truck Ladder"),
    (545, "Hustler"),
    (546, "Intruder"),
    (547, "Primo"),
    (548, "Cargobob"),
    (549, "Tampa"),
    (550, "Sunrise"),
    (551, "Merit"),
    (552, "Utility Van"),
    (553, "Nevada"),
    (554, "Yosemite"),
    (555, "Windsor"),
    (556, "Monster 2"),
    (557, "Monster 3"),
    (558, "Uranus"),
    (559, "Jester"),
    (560, "Sultan"),
    (561, "Stratum"),
    (562, "Elegy"),
    (563, "Raindance"),
    (564, "RC Tiger"),
    (565, "Flash"),
    (566, "Tahoma"),
    (567, "Savanna"),
    (568, "Bandito"),
    (569, "Freight Train Flatbed"),
    (570, "Streak Train Trailer"),
    (571, "Kart"),
    (572, "Mower"),
    (573, "Dune"),
    (574, "Sweeper"),
    (575, "Broadway"),
    (576, "Tornado"),
    (577, "AT-400"),
    (578, "DFT-30"),
    (579, "Huntley"),
    (580, "Stafford"),
    (581, "BF-400"),
    (582, "Newsvan"),
    (583, "Tug"),
    (584, "Trailer (Tanker Commando)"),
    (585, "Emperor"),
    (586, "Wayfarer"),
    (587, "Euros"),
    (588, "Hotdog"),
    (589, "Club"),
    (590, "Box Freight"),
    (591, "Trailer 3"),
    (592, "Andromada"),
    (593, "Dodo"),
    (594, "RC Cam"),
    (595, "Launch"),
    (596, "Police LS"),
    (597, "Police SF"),
    (598, "Police LV"),
    (599, "Police Ranger"),
    (600, "Picador"),
    (601, "S.W.A.T."),
    (602, "Alpha"),
    (603, "Phoenix"),
    (604, "Glendale Damaged"),
    (605, "Sadler Damaged"),
    (606, "Baggage Trailer (covered)"),
    (607, "Baggage Trailer (Uncovered)"),
    (608, "Trailer (Stairs)"),
    (609, "Boxville Mission"),
    (610, "Farm Trailer"),
    (611, "Street Clean Trailer"),
];

/// The name of game vehicle model `model`; None for a model that is not a vehicle.
pub(crate) fn name(model: u16) -> Option<&'static str> {
    NAMES.get(usize::from(model.checked_sub(400)?)).map(|&(_, name)| name)
}

/// The kind of a vehicle model: which frames its model has and how the game moves them. The remote-controlled models are
/// of the kinds of their full-size likes (the RC Baron a plane, the RC Raider and Goblin helicopters, the others cars).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleKind {
    Car,
    MonsterTruck,
    Quad,
    Helicopter,
    Plane,
    Boat,
    Train,
    Bike,
    Bicycle,
    Trailer,
}

/// The game's frame table of each vehicle model `400..=611` (0 car, 1 monster truck, 2 quad, 3 helicopter, 4 plane,
/// 5 boat, 6 train, 9 bike, 10 bicycle, 11 trailer), measured on the target game build. Indexed by `model - 400`.
const KINDS: [u8; 212] = [
    0, 0, 0, 0, 0, 0, 1, 0, 0, 0, // 400
    0, 0, 0, 0, 0, 0, 0, 3, 0, 0, // 410
    0, 0, 0, 0, 0, 3, 0, 0, 0, 0, // 420
    5, 0, 0, 0, 0, 11, 0, 0, 0, 0, // 430
    0, 0, 0, 0, 1, 0, 5, 3, 9, 6, // 440
    11, 0, 5, 5, 5, 0, 0, 0, 0, 0, // 450
    4, 9, 9, 9, 4, 3, 0, 0, 9, 3, // 460
    0, 2, 5, 5, 0, 0, 4, 0, 0, 0, // 470
    0, 10, 0, 0, 5, 0, 0, 3, 3, 0, // 480
    0, 0, 0, 5, 0, 0, 0, 3, 0, 0, // 490
    0, 3, 0, 0, 0, 0, 0, 0, 0, 10, // 500
    10, 4, 4, 4, 0, 0, 0, 0, 0, 4, // 510
    4, 9, 9, 9, 0, 0, 0, 0, 0, 0, // 520
    0, 0, 0, 0, 0, 0, 0, 6, 6, 4, // 530
    0, 0, 0, 0, 0, 0, 0, 0, 3, 0, // 540
    0, 0, 0, 4, 0, 0, 1, 1, 0, 0, // 550
    0, 0, 0, 3, 0, 0, 0, 0, 0, 6, // 560
    6, 0, 0, 1, 0, 0, 0, 4, 0, 0, // 570
    0, 9, 0, 0, 11, 0, 9, 0, 0, 0, // 580
    6, 11, 4, 4, 0, 5, 0, 0, 0, 0, // 590
    0, 0, 0, 0, 0, 0, 11, 11, 11, 0, // 600
    11, 11, // 610
];

/// The moving and special parts (`misc_*` frames) the mesh of each game vehicle model has among the frames of its kind,
/// measured on the target game build: the game moves them, or fires, sprays, tows and hitches from them, and a model
/// without one breaks that feature (a Rhino firing from no barrel throws itself into the air).
const BASE_PARTS: &[(u16, &[&str])] = &[
    (403, &["misc_a"]),
    (406, &["misc_a"]),
    (407, &["misc_a"]),
    (412, &["misc_a", "misc_b"]),
    (424, &["misc_a", "misc_b", "misc_c", "misc_d", "misc_e"]),
    (432, &["misc_a", "misc_b", "misc_c"]),
    (434, &["misc_a", "misc_b", "misc_c", "misc_d", "misc_e"]),
    (435, &["misc_a"]),
    (443, &["misc_a", "misc_b"]),
    (450, &["misc_a"]),
    (477, &["misc_a"]),
    (485, &["misc_a", "misc_b"]),
    (486, &["misc_a"]),
    (495, &["misc_a", "misc_b"]),
    (513, &["misc_a", "misc_b"]),
    (514, &["misc_a"]),
    (515, &["misc_a"]),
    (519, &["misc_a"]),
    (520, &["misc_a", "misc_b"]),
    (524, &["misc_a", "misc_b"]),
    (525, &["misc_a", "misc_b"]),
    (530, &["misc_a"]),
    (531, &["misc_a"]),
    (532, &["misc_a", "misc_b", "misc_c", "misc_d"]),
    (534, &["misc_a", "misc_b", "misc_c"]),
    (535, &["misc_a", "misc_b"]),
    (536, &["misc_a", "misc_b", "misc_c"]),
    (539, &["misc_a", "misc_b"]),
    (544, &["misc_a", "misc_b", "misc_c"]),
    (552, &["misc_a"]),
    (564, &["misc_a", "misc_b", "misc_c"]),
    (566, &["misc_a", "misc_b"]),
    (567, &["misc_a", "misc_b", "misc_c"]),
    (568, &["misc_a", "misc_b", "misc_c", "misc_d", "misc_e"]),
    (575, &["misc_a", "misc_b"]),
    (576, &["misc_a", "misc_b"]),
    (577, &["misc_a"]),
    (582, &["misc_a"]),
    (583, &["misc_b"]),
    (584, &["misc_a"]),
    (591, &["misc_a", "misc_b"]),
    (592, &["misc_a", "misc_b"]),
    (601, &["misc_a", "misc_b", "misc_c"]),
    (603, &["misc_a"]),
    (606, &["misc_a", "misc_b"]),
    (607, &["misc_a", "misc_b"]),
    (610, &["misc_b"]),
    (611, &["misc_a"]),
];

/// The `misc_*` frames a resource vehicle model on base `model` must have.
pub(crate) fn base_parts(model: u16) -> &'static [&'static str] {
    BASE_PARTS
        .iter()
        .find(|(m, _)| *m == model)
        .map_or(&[], |(_, parts)| parts)
}

/// The kind of vehicle model `model`; None for a model that is not a vehicle.
pub(crate) fn vehicle_kind(model: u16) -> Option<VehicleKind> {
    let k = KINDS.get(usize::from(model.checked_sub(400)?))?;
    Some(match k {
        0 => VehicleKind::Car,
        1 => VehicleKind::MonsterTruck,
        2 => VehicleKind::Quad,
        3 => VehicleKind::Helicopter,
        4 => VehicleKind::Plane,
        5 => VehicleKind::Boat,
        6 => VehicleKind::Train,
        9 => VehicleKind::Bike,
        10 => VehicleKind::Bicycle,
        _ => VehicleKind::Trailer,
    })
}

/// How many wheels of `model` its controller reports on the ground (`VehicleState.wheels`): two on a bike, none on a
/// boat or a train (its wheels run on rails), four on every other vehicle (a helicopter's skids, a plane's landing gear
/// and a trailer's wheels count as such).
pub(crate) fn wheel_count(model: u16) -> usize {
    match vehicle_kind(model) {
        Some(VehicleKind::Bike | VehicleKind::Bicycle) => 2,
        Some(VehicleKind::Boat | VehicleKind::Train) | None => 0,
        Some(_) => 4,
    }
}

/// How far the collision box of each vehicle model `400..=611` goes from the model's origin, to its farthest corner, in
/// decimeters rounded up; measured on the target game build with the model loaded alone (a vehicle in the world can
/// reach a little lower, to its wheels). Indexed by `model - 400`.
const REACHES: [u16; 212] = [
    30, 33, 33, 53, 33, 34, 68, 49, 60, 44, // 400
    29, 33, 40, 34, 45, 31, 46, 124, 33, 35, // 410
    34, 35, 31, 37, 25, 101, 34, 46, 39, 29, // 420
    93, 67, 55, 59, 27, 74, 32, 64, 33, 30, // 430
    34, 10, 37, 105, 39, 33, 91, 77, 15, 54, // 440
    72, 31, 77, 87, 123, 55, 57, 21, 34, 33, // 450
    90, 16, 15, 15, 13, 10, 35, 36, 14, 77, // 460
    33, 15, 55, 33, 34, 33, 81, 34, 32, 35, // 470
    30, 13, 33, 35, 139, 24, 51, 80, 69, 33, // 480
    40, 35, 35, 95, 36, 33, 28, 80, 42, 43, // 490
    30, 10, 33, 34, 34, 33, 30, 37, 47, 13, // 500
    11, 153, 66, 64, 55, 56, 35, 36, 34, 145, // 510
    85, 16, 16, 16, 52, 40, 30, 33, 33, 32, // 520
    27, 23, 75, 31, 34, 32, 35, 98, 89, 27, // 530
    34, 28, 36, 33, 69, 28, 34, 33, 127, 31, // 540
    34, 38, 41, 190, 36, 29, 41, 40, 30, 31, // 550
    31, 33, 30, 98, 10, 28, 36, 37, 28, 97, // 560
    110, 17, 18, 43, 25, 34, 36, 472, 63, 36, // 570
    34, 16, 42, 26, 84, 37, 18, 33, 60, 30, // 580
    97, 74, 376, 95, 18, 70, 34, 34, 33, 36, // 590
    34, 43, 31, 34, 35, 33, 25, 24, 41, 42, // 600
    17, 22, // 610
];

/// How far a vehicle of game model `model` reaches from its origin, in meters; None for a model that is not a vehicle.
pub(crate) fn reach(model: u16) -> Option<f32> {
    let idx = usize::from(model.checked_sub(400)?);
    REACHES.get(idx).map(|&dm| f32::from(dm) / 10.0)
}

/// The extras of each vehicle model `400..=611`, measured on the target game build: how many its mesh has, and its rules
/// for choosing them (the `comprules` of the game's vehicle definitions). Indexed by `model - 400`.
#[rustfmt::skip]
const EXTRAS: [(u8, u32); 212] = [
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (1, 0x00000000), // 400
    (0, 0x00000000), (0, 0x00000000), (3, 0x00000000), (1, 0x00000000), (0, 0x00000000), // 405
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (1, 0x00000000), (4, 0x00000000), // 410
    (2, 0x00000000), (2, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 415
    (0, 0x00001F10), (0, 0x00000000), (2, 0x00000000), (2, 0x00000000), (1, 0x00000000), // 420
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (2, 0x00003F10), (0, 0x00000000), // 425
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (2, 0x00001F10), (1, 0x00000000), // 430
    (6, 0x00000000), (0, 0x00000000), (2, 0x00001F10), (0, 0x00001F10), (3, 0x00003210), // 435
    (6, 0x00000000), (0, 0x00000000), (3, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 440
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00001012), // 445
    (1, 0x00000000), (0, 0x00000000), (0, 0x00004FFF), (2, 0x00003F01), (0, 0x00004FFF), // 450
    (3, 0x00004FFF), (4, 0x00000000), (6, 0x30123345), (0, 0x00000000), (1, 0x00000000), // 455
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 460
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 465
    (3, 0x00000000), (0, 0x00000000), (3, 0x00003012), (0, 0x00000000), (0, 0x00000000), // 470
    (0, 0x00002FF0), (0, 0x00000000), (1, 0x00000000), (3, 0x00000000), (0, 0x00000000), // 475
    (0, 0x00002FF0), (0, 0x00000000), (1, 0x00000000), (2, 0x00000000), (1, 0x00000000), // 480
    (3, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 485
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 490
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (4, 0x00000000), // 495
    (2, 0x00000000), (0, 0x00000000), (6, 0x00004FFF), (6, 0x00004FFF), (6, 0x00004FFF), // 500
    (0, 0x00000000), (1, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 505
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 510
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 515
    (0, 0x00000000), (5, 0x3F341210), (5, 0x1F341210), (0, 0x00000000), (0, 0x00000000), // 520
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 525
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 530
    (2, 0x00001F10), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 535
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (4, 0x00000000), (0, 0x00000000), // 540
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 545
    (0, 0x00000000), (0, 0x00000000), (2, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 550
    (1, 0x00000000), (3, 0x00000000), (2, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 555
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 560
    (0, 0x00000000), (0, 0x00000000), (0, 0x00002FF0), (0, 0x00000000), (0, 0x00000000), // 565
    (0, 0x00000000), (2, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 570
    (0, 0x00002FF0), (0, 0x00002FF0), (0, 0x00000000), (0, 0x00004FFF), (0, 0x00000000), // 575
    (0, 0x00000000), (5, 0x3F341210), (0, 0x00000000), (2, 0x00000000), (0, 0x00000000), // 580
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 585
    (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 590
    (2, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 595
    (2, 0x00000000), (4, 0x00000000), (0, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 600
    (4, 0x00000000), (0, 0x00000000), (3, 0x00000000), (0, 0x00000000), (0, 0x00000000), // 605
    (0, 0x00000000), (0, 0x00000000), // 610
];

/// The extras a vehicle of game model `model` can show: the frames `extra1` .. its mesh has, as the game counts them.
pub(crate) fn extra_count(model: u16) -> u8 {
    model
        .checked_sub(400)
        .and_then(|i| EXTRAS.get(usize::from(i)))
        .map_or(0, |&(count, _)| count)
}

// A rule of `comprules`, for each of its two groups of three listed extras (4 bits each, 0xF = none): one of them, one
// only in rain, one of them or none, any of the first five.
const RULE_ONE: u32 = 1;
const RULE_ONE_IN_RAIN: u32 = 2;
const RULE_ONE_OR_NONE: u32 = 3;
const RULE_ANY: u32 = 4;
const NO_EXTRA: u32 = 0xF;

/// The extras a new vehicle of game model `model` shows, picked as the game picks them for a vehicle it builds in dry
/// weather. `count`: the extras the vehicle's own model has (a resource vehicle model's, ADR 0079); a pick past them shows
/// none. `draw(n)` returns a number below `n` (0 for 0), each as likely.
pub(crate) fn random_variant(model: u16, count: u8, draw: &mut impl FnMut(u32) -> u32) -> VehicleVariant {
    let rules = model
        .checked_sub(400)
        .and_then(|i| EXTRAS.get(usize::from(i)))
        .map_or(0, |&(_, rules)| rules);
    let (rule_a, listed_a) = (rules >> 12 & 0xF, rules & 0xFFF);
    let (rule_b, listed_b) = (rules >> 28, rules >> 16 & 0xFFF);
    // Rain never counts: the server has no weather of its own.
    let valid = |rule: u32| rule != 0 && rule != RULE_ONE_IN_RAIN;
    // The extras of the model no valid rule lists; none when the first group may take any.
    let unlisted = || -> Vec<u32> {
        if valid(rule_a) && rule_a == RULE_ANY {
            return Vec::new();
        }
        let listed = |group: u32| (0..3).map(move |i| group >> (4 * i) & 0xF);
        let mut taken = Vec::new();
        if valid(rule_a) {
            taken.extend(listed(listed_a));
        }
        if valid(rule_b) {
            taken.extend(listed(listed_b));
        }
        (0..u32::from(count)).filter(|e| !taken.contains(e)).collect()
    };
    let any_unlisted = |draw: &mut dyn FnMut(u32) -> u32| -> Option<u32> {
        let free = unlisted();
        (draw(3) < 2 && !free.is_empty()).then(|| free[draw(free.len() as u32) as usize])
    };
    let first = if valid(rule_a) {
        choose(rule_a, listed_a, draw)
    } else {
        any_unlisted(draw)
    };
    let second = if valid(rule_b) {
        choose(rule_b, listed_b, draw)
    } else if valid(rule_a) {
        any_unlisted(draw)
    } else {
        None
    };
    [first, second].map(|e| e.filter(|&e| e < u32::from(count)).map(|e| e as u8))
}

// One extra of a group by its rule, as the game draws it.
fn choose(rule: u32, group: u32, draw: &mut dyn FnMut(u32) -> u32) -> Option<u32> {
    // The game counts the listed extras up to the last one that is not 0.
    let mut listed = 0;
    let mut rest = group;
    while rest != 0 {
        listed += u32::from(rest & 0xF != NO_EXTRA);
        rest >>= 4;
    }
    let nth = |n: u32| Some(group >> (4 * n) & 0xF);
    match rule {
        RULE_ONE | RULE_ONE_IN_RAIN => nth(draw(listed)),
        RULE_ONE_OR_NONE => draw(listed + 1).checked_sub(1).and_then(nth),
        RULE_ANY => Some(draw(5)),
        _ => None,
    }
}

/// Whether a resource vehicle model (ADR 0079) may take `model` as its base: any vehicle the server spawns. A train
/// carriage comes with its engine, so a model takes one as its base only to replace it (ADR 0081). The vehicle keeps
/// every feature the game ties to its base's model number.
pub(crate) fn is_vehicle_base(model: u16) -> bool {
    is_spawnable(model)
}

/// Whether the server spawns `model`: a vehicle model other than a train carriage.
pub(crate) fn is_spawnable(model: u16) -> bool {
    seat_entry(model).is_some()
}

/// Seats of a spawnable vehicle model, the driver's included: none for a trailer, an RC model (driven remotely) and a
/// non-vehicle. A train's seats are its engine's (the driver and its passengers) followed by `TRAIN_CARRIAGE_SEATS`
/// passenger seats per carriage, in train order.
pub(crate) fn seat_count(model: u16) -> usize {
    if is_rc(model) {
        return 0;
    }
    match seat_entry(model) {
        Some(TR) | None => 0,
        Some(passengers) => usize::from(passengers) + 1 + train_carriages(model) * TRAIN_CARRIAGE_SEATS,
    }
}

/// Passenger seats of each carriage of a train.
pub(crate) const TRAIN_CARRIAGE_SEATS: usize = 5;

/// Carriages a train engine pulls: three for the freight and passenger engines, none for the tram and any other model.
pub(crate) fn train_carriages(model: u16) -> usize {
    match model {
        537 | 538 => 3,
        _ => 0,
    }
}

/// The carriage (0 = the engine) whose seat is server seat `seat` of `model`: 0 for the engine's seats and any other
/// vehicle, the last carriage for a seat past the train's.
pub(crate) fn train_carriage_of_seat(model: u16, seat: u8) -> usize {
    let carriages = train_carriages(model);
    let engine_seats = seat_count(model) - carriages * TRAIN_CARRIAGE_SEATS;
    usize::from(seat)
        .checked_sub(engine_seats)
        .map_or(0, |s| (s / TRAIN_CARRIAGE_SEATS + 1).min(carriages))
}

/// Trailers: towed only, never driven.
pub(crate) fn is_trailer(model: u16) -> bool {
    seat_entry(model) == Some(TR)
}

/// Train engines: the freight (537) and passenger (538) engines, each spawned with three carriages, and the tram (449).
pub(crate) fn is_train(model: u16) -> bool {
    matches!(model, 449 | 537 | 538)
}

/// Motorbikes and bicycles.
pub(crate) fn is_bike(model: u16) -> bool {
    matches!(
        model,
        448 | 461 | 462 | 463 | 468 | 481 | 509 | 510 | 521 | 522 | 523 | 581 | 586
    )
}

/// Whether `model` moves by the car physics: neither a bike, a boat, a train nor an aircraft.
pub(crate) fn is_car(model: u16) -> bool {
    !is_bike(model) && !is_boat(model) && !is_train(model) && !is_aircraft(model)
}

/// Whether `model` is a bicycle: its rider pedals.
pub(crate) fn is_bicycle(model: u16) -> bool {
    matches!(model, 481 | 509 | 510)
}

/// Spawnable models of the car class (aircraft and the quad bike included): only they take part in a tow link, bikes,
/// boats and trains have none.
pub(crate) fn has_tow_link(model: u16) -> bool {
    is_spawnable(model) && !is_bike(model) && !is_boat(model) && !is_train(model)
}

const TOW_TRUCK: u16 = 525;
const TRACTOR: u16 = 531;
const FARM_TRAILER: u16 = 610;

/// Whether the game itself hitches `trailer` to `tractor` when they meet: the tow truck and the farm tractor take any
/// car that is not a trailer (the tractor also its farm trailer), the semi trucks any trailer, the utility van its
/// trailer, the baggage tug the baggage trailers and the stairs, a baggage trailer the next trailer.
pub(crate) fn tows(tractor: u16, trailer: u16) -> bool {
    let car = has_tow_link(trailer) && !is_trailer(trailer);
    match tractor {
        TOW_TRUCK => car,
        TRACTOR => car || trailer == FARM_TRAILER,
        403 | 514 | 515 | 606 | 607 => is_trailer(trailer),
        552 => trailer == 611,
        485 | 583 => matches!(trailer, 606..=608),
        _ => false,
    }
}

/// The small remote-controlled models (RC Bandit, Baron, Raider, Goblin, Tiger, Cam): a player drives one from where
/// the body stands, nobody sits in it.
pub(crate) fn is_rc(model: u16) -> bool {
    matches!(model, 441 | 464 | 465 | 501 | 564 | 594)
}

/// The RC Bandit: a crash blows it up as well as its driver's fire key.
pub(crate) fn detonates_on_contact(model: u16) -> bool {
    model == 441
}

/// Planes and helicopters: the classes whose crash blows them up at once, without burning first.
pub(crate) fn is_aircraft(model: u16) -> bool {
    matches!(
        model,
        417 | 425
            | 447
            | 460
            | 464
            | 465
            | 469
            | 476
            | 487
            | 488
            | 497
            | 501
            | 511
            | 512
            | 513
            | 519
            | 520
            | 539
            | 548
            | 553
            | 563
            | 577
            | 592
            | 593
    )
}

/// Boats.
pub(crate) fn is_boat(model: u16) -> bool {
    matches!(model, 430 | 446 | 452 | 453 | 454 | 472 | 473 | 484 | 493 | 595)
}

/// Helicopters, the RC Raider and Goblin among them: the class whose winch the game runs.
pub(crate) fn is_helicopter(model: u16) -> bool {
    matches!(model, 417 | 425 | 447 | 465 | 469 | 487 | 488 | 497 | 501 | 548 | 563)
}

/// The police Maverick: the one helicopter whose pilot switches a searchlight.
pub(crate) const POLICE_MAVERICK: u16 = 497;

const QUAD: u16 = 471;
const DINGHY: u16 = 473;
const VORTEX: u16 = 539;

/// Whether a winch picks up `model`: the small magnet only the RC Tiger, the magnet a car, a monster truck or a
/// motorbike, and of the other classes only the Dinghy and the Vortex (the quad, bicycles, trailers, trains, other boats
/// and aircraft never).
pub(crate) fn liftable(model: u16, small_magnet: bool) -> bool {
    if small_magnet {
        return model == RC_TIGER;
    }
    let bicycle = matches!(model, 481 | 509 | 510);
    match model {
        DINGHY | VORTEX => true,
        _ => {
            is_spawnable(model)
                && !is_trailer(model)
                && !is_train(model)
                && !is_boat(model)
                && !is_aircraft(model)
                && !bicycle
                && model != QUAD
        }
    }
}

pub(crate) const RHINO: u16 = 432;
pub(crate) const RC_TIGER: u16 = 564;
pub(crate) const FIRETRUCK: u16 = 407;
pub(crate) const SWAT_VAN: u16 = 601;

/// The weapon a driver fires from the vehicle itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleWeapon {
    /// Hitscan guns: the damage weapon id of a hit and the rays of one volley.
    Guns { weapon: u32, rays: u8 },
    /// The Rhino cannon: one aim ray, an explosion where it hits.
    Cannon,
}

/// A vehicle weapon and the bounds of a `VehicleShot` volley. Like `weapons::HitscanSpec`, sanity bounds, not game
/// values: the interval is half the game's, the range clears the longest legitimate ray.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VehicleWeaponSpec {
    pub weapon: VehicleWeapon,
    pub min_interval: Duration,
    pub range: f32,
}

impl VehicleWeaponSpec {
    /// The rays one volley carries.
    pub(crate) fn rays(&self) -> u8 {
        match self.weapon {
            VehicleWeapon::Guns { rays, .. } => rays,
            VehicleWeapon::Cannon => 1,
        }
    }
}

// Rays that end at the aim range of the weapon (the Predator's guns, the cannon), lengthened by the auto-aim's tilt.
const VEHICLE_AIM_RANGE: f32 = 90.0;

/// The weapon of a vehicle model its driver fires: the guns of the Hunter (minigun 38), Sea Sparrow and Rustler (M4
/// 31; the Rustler fires two at once), the Predator's pair (their hit is 52, the drive-by sub-machine gun), the Rhino
/// cannon; driven remotely, the RC Baron's gun (M4) and the RC Tiger's minigun (with its detonation off).
pub(crate) fn vehicle_weapon(model: u16) -> Option<VehicleWeaponSpec> {
    let gun_range = |weapon| weapons::hitscan_spec(weapon).map_or(0.0, |s| s.range);
    let (weapon, game_interval_ms, range) = match model {
        425 => (VehicleWeapon::Guns { weapon: 38, rays: 1 }, 60, gun_range(38)),
        447 | 464 => (VehicleWeapon::Guns { weapon: 31, rays: 1 }, 40, gun_range(31)),
        RC_TIGER => (VehicleWeapon::Guns { weapon: 38, rays: 1 }, 60, gun_range(38)),
        476 => (VehicleWeapon::Guns { weapon: 31, rays: 2 }, 80, gun_range(31)),
        430 => (VehicleWeapon::Guns { weapon: 52, rays: 2 }, 150, VEHICLE_AIM_RANGE),
        RHINO => (VehicleWeapon::Cannon, 800, VEHICLE_AIM_RANGE),
        _ => return None,
    };
    Some(VehicleWeaponSpec {
        weapon,
        min_interval: Duration::from_millis(game_interval_ms / 2),
        range,
    })
}

/// The tow truck's and farm tractor's boom: the game also moves it on a hitch made on its controller's copy, with
/// nobody at the wheel.
pub(crate) fn has_boom(model: u16) -> bool {
    matches!(model, TOW_TRUCK | TRACTOR)
}

/// How fast the game moves a part that carries collision, units per second: down (toward 0) and up. The Forklift lowers
/// its fork twice as fast as any part moves otherwise. None for a part without collision.
pub(crate) fn part_speed(model: u16) -> Option<(f32, f32)> {
    match model {
        530 => Some((1000.0, 500.0)),
        406 | 443 | 486 | 592 => Some((500.0, 500.0)),
        _ => None,
    }
}

/// Models with a turret the driver aims: the Rhino and the water cannons.
pub(crate) fn has_turret(model: u16) -> bool {
    matches!(model, RHINO | FIRETRUCK | SWAT_VAN)
}

/// Planes whose landing gear retracts, those with a gear-up drag below 1 in the game's flying handling: the Rustler,
/// Shamal, Hydra, Nevada, AT-400 and Andromada. The game never moves the RC Baron's.
pub(crate) fn has_landing_gear(model: u16) -> bool {
    matches!(model, 476 | 519 | 520 | 553 | 577 | 592)
}

/// Models with a water cannon.
pub(crate) fn has_water_cannon(model: u16) -> bool {
    matches!(model, FIRETRUCK | SWAT_VAN)
}

/// Models whose siren the driver switches with the horn: the Firetruck, Ambulance and Mr Whoopee, and the law
/// enforcement cars and motorbike (not the Rhino, nor the Predator boat, whose siren the game keeps silent).
pub(crate) fn has_siren(model: u16) -> bool {
    matches!(model, 407 | 416 | 423 | 427 | 433 | 490 | 523 | 528 | 596..=599 | 601)
}

/// Models a siren can be given to: the cars and bikes, and the Vortex. The game keeps a siren silent on boats, planes and
/// helicopters, trains, trailers and RC models, and their driver cannot switch one.
pub(crate) fn siren_capable(model: u16) -> bool {
    is_spawnable(model)
        && !is_boat(model)
        && !is_train(model)
        && !is_trailer(model)
        && !is_rc(model)
        && (!is_aircraft(model) || model == VORTEX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_follow_the_models_one_each() {
        for (i, &(model, name)) in NAMES.iter().enumerate() {
            assert_eq!(usize::from(model), 400 + i, "{name}");
            assert!(!name.is_empty(), "{model}");
        }
    }

    #[test]
    fn a_resource_vehicle_takes_any_spawned_vehicle_as_its_base() {
        for base in [
            451, 596, 407, 432, 525, 531, 514, 420, 530, 441, 520, 435, 522, 473, 538, 449, 481,
        ] {
            assert!(is_vehicle_base(base), "{base}");
        }
        for not_base in [569, 570, 590, 399, 612, 3095] {
            assert!(!is_vehicle_base(not_base), "{not_base}");
        }
    }

    #[test]
    fn every_vehicle_model_has_its_kind() {
        assert_eq!(vehicle_kind(451), Some(VehicleKind::Car));
        assert_eq!(vehicle_kind(406), Some(VehicleKind::MonsterTruck));
        assert_eq!(vehicle_kind(471), Some(VehicleKind::Quad));
        assert_eq!(vehicle_kind(487), Some(VehicleKind::Helicopter));
        assert_eq!(vehicle_kind(465), Some(VehicleKind::Helicopter));
        assert_eq!(vehicle_kind(464), Some(VehicleKind::Plane));
        assert_eq!(vehicle_kind(430), Some(VehicleKind::Boat));
        assert_eq!(vehicle_kind(538), Some(VehicleKind::Train));
        assert_eq!(vehicle_kind(522), Some(VehicleKind::Bike));
        assert_eq!(vehicle_kind(509), Some(VehicleKind::Bicycle));
        assert_eq!(vehicle_kind(435), Some(VehicleKind::Trailer));
        assert_eq!(vehicle_kind(441), Some(VehicleKind::Car));
        assert_eq!(vehicle_kind(399), None);
        assert_eq!(vehicle_kind(612), None);
    }

    #[test]
    fn seat_table_covers_known_models() {
        assert_eq!(seat_count(400), 4); // landstalker
        assert_eq!(seat_count(411), 2); // infernus
        assert_eq!(seat_count(431), 9); // bus
        assert_eq!(seat_count(425), 1); // hunter
        assert!(is_spawnable(449) && is_train(449) && seat_count(449) == 6); // tram
        // The engine's six seats, then five per carriage.
        assert!(is_train(537) && is_train(538) && seat_count(537) == 21 && seat_count(538) == 21);
        let carriages: Vec<usize> = [0, 5, 6, 10, 11, 20]
            .map(|seat| train_carriage_of_seat(538, seat))
            .into();
        assert_eq!(carriages, [0, 0, 1, 1, 2, 3]);
        assert!(train_carriage_of_seat(449, 5) == 0 && train_carriage_of_seat(400, 3) == 0);
        assert!(!is_spawnable(569) && !is_spawnable(570) && !is_spawnable(590)); // carriages
        assert!(!is_train(400) && !is_train(570));
        assert!(is_spawnable(435) && is_trailer(435) && seat_count(435) == 0); // trailer
        assert!(!is_trailer(403));
        assert!(!is_spawnable(399) && !is_spawnable(612));
    }

    #[test]
    fn a_models_own_siren_is_one_it_can_have() {
        for model in 400..612 {
            assert!(!has_siren(model) || siren_capable(model), "model {model}");
        }
        assert!(siren_capable(457) && siren_capable(539) && siren_capable(510));
        assert!(!siren_capable(430) && !siren_capable(497) && !siren_capable(538) && !siren_capable(594));
    }

    #[test]
    fn tow_pairs_follow_the_game() {
        assert!(
            tows(525, 400) && tows(525, 425),
            "the tow truck takes any car, an aircraft too"
        );
        assert!(
            !tows(525, 435) && !tows(525, 522) && !tows(525, 446),
            "no trailer, bike or boat"
        );
        assert!(tows(531, 610) && tows(531, 400) && !tows(531, 435));
        assert!(tows(403, 435) && tows(514, 584) && tows(515, 450) && !tows(403, 400));
        assert!(tows(552, 611) && !tows(552, 435));
        assert!(tows(485, 606) && tows(606, 607) && tows(583, 608) && !tows(485, 435));
        assert!(!tows(591, 435), "a trailer tows only as a baggage trailer");
        assert!(!tows(400, 435), "a plain car hitches nothing by itself");
        assert!(has_tow_link(471) && !has_tow_link(522) && !has_tow_link(453) && !has_tow_link(537));
        assert!(!tows(525, 449), "the tow truck takes no train");
    }

    #[test]
    fn weapon_table_covers_the_armed_models() {
        let guns = |model| vehicle_weapon(model).map(|s| (s.weapon, s.rays()));
        assert_eq!(guns(425), Some((VehicleWeapon::Guns { weapon: 38, rays: 1 }, 1))); // hunter
        assert_eq!(guns(447), Some((VehicleWeapon::Guns { weapon: 31, rays: 1 }, 1))); // sea sparrow
        assert_eq!(guns(476), Some((VehicleWeapon::Guns { weapon: 31, rays: 2 }, 2))); // rustler
        assert_eq!(guns(430), Some((VehicleWeapon::Guns { weapon: 52, rays: 2 }, 2))); // predator
        assert_eq!(guns(RHINO), Some((VehicleWeapon::Cannon, 1)));
        assert_eq!(guns(520), None, "the hydra fires only ordnance");
        assert_eq!(guns(464), Some((VehicleWeapon::Guns { weapon: 31, rays: 1 }, 1))); // rc baron
        assert_eq!(guns(564), Some((VehicleWeapon::Guns { weapon: 38, rays: 1 }, 1))); // rc tiger
        assert_eq!(guns(441), None, "the rc bandit only blows up");
        assert!(vehicle_weapon(425).unwrap().range > 0.0);
        assert!(has_turret(FIRETRUCK) && has_water_cannon(SWAT_VAN) && !has_water_cannon(RHINO));
    }

    // Draws the numbers of `script` in turn, each checked to be below the bound the pick asks for.
    fn scripted(script: &[u32]) -> impl FnMut(u32) -> u32 + '_ {
        let mut next = script.iter();
        move |n| {
            let v = *next.next().expect("a draw the script has");
            assert!(v < n.max(1), "{v} drawn below {n}");
            v
        }
    }

    const MULE: u16 = 414;
    const CADDY: u16 = 457;
    const PCJ: u16 = 521;
    const MESA: u16 = 502;
    const TAXI: u16 = 420;

    #[test]
    fn a_model_without_rules_shows_one_of_its_extras_twice_in_three() {
        assert_eq!(extra_count(MULE), 4);
        assert_eq!(random_variant(MULE, 4, &mut scripted(&[1, 3])), [Some(3), None]);
        assert_eq!(random_variant(MULE, 4, &mut scripted(&[2])), [None, None]);
        // A resource vehicle model with fewer extras picks among its own.
        assert_eq!(random_variant(MULE, 2, &mut scripted(&[0, 1])), [Some(1), None]);
    }

    #[test]
    fn the_rules_pick_from_their_listed_extras() {
        // The Caddy: one of extras 5, 4, 3 or none, and one of 2, 1 or none (the game counts a group's extras up to its
        // last one that is not 0, so its 0 is never drawn).
        assert_eq!(random_variant(CADDY, 6, &mut scripted(&[1, 2])), [Some(5), Some(1)]);
        assert_eq!(random_variant(CADDY, 6, &mut scripted(&[0, 0])), [None, None]);
        // The PCJ-600: always one of 0, 1, 2, and one of 4, 3 or none.
        assert_eq!(random_variant(PCJ, 5, &mut scripted(&[2, 2])), [Some(2), Some(3)]);
        assert_eq!(random_variant(PCJ, 5, &mut scripted(&[0, 0])), [Some(0), None]);
        // A listed extra past a resource vehicle model's own shows none.
        assert_eq!(random_variant(PCJ, 1, &mut scripted(&[2, 0])), [None, None]);
        // Any of the first five, and nothing else beside it.
        assert_eq!(random_variant(MESA, 6, &mut scripted(&[4, 0])), [Some(4), None]);
        // Rules over a mesh without extras show nothing.
        assert_eq!(extra_count(TAXI), 0);
        assert_eq!(random_variant(TAXI, 0, &mut scripted(&[0, 0])), [None, None]);
    }

    #[test]
    fn every_pick_is_an_extra_its_model_has() {
        let mut seed = 0x2545_F491_u32;
        let mut draw = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            if n == 0 { 0 } else { seed % n }
        };
        for model in 400..=611 {
            let count = extra_count(model);
            for _ in 0..64 {
                let [first, second] = random_variant(model, count, &mut draw);
                for e in [first, second].into_iter().flatten() {
                    assert!(e < count, "model {model}: extra {e} of {count}");
                }
            }
        }
        // Trains have none.
        assert!([449, 537, 538, 569, 570, 590].iter().all(|&m| extra_count(m) == 0));
    }
}
