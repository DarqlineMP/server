//! The game's mod shops and Pay'n'Spray garages (ADR 0140), as its data files and its shop script have them: where they
//! are, what each sells and for how much, the camera on each part, the garages that respray and the colors each vehicle
//! model comes in. The runtime is `roster::shops` and `sdk::shops`.

use crate::vehicle_tuning;

/// What a mod shop sells and to whom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trade {
    TransFender,
    LocoLowCo,
    WheelArchAngels,
}

impl Trade {
    /// Its name in the Lua API.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Trade::TransFender => "transfender",
            Trade::LocoLowCo => "loco_low_co",
            Trade::WheelArchAngels => "wheel_arch_angels",
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Trade::TransFender => "TransFender",
            Trade::LocoLowCo => "Loco Low Co.",
            Trade::WheelArchAngels => "Wheel Arch Angels",
        }
    }

    /// The interior it is in.
    pub(crate) fn interior(self) -> i32 {
        match self {
            Trade::TransFender => 1,
            Trade::LocoLowCo => 2,
            Trade::WheelArchAngels => 3,
        }
    }

    /// Where a vehicle stands in it: the floor under it, which clients keep at the visible one. It faces
    /// `INSIDE_HEADING`.
    pub(crate) fn floor(self) -> [f32; 3] {
        match self {
            Trade::TransFender => [617.536, -1.99, 999.9],
            Trade::LocoLowCo => [616.783, -74.815, 997.014],
            Trade::WheelArchAngels => [615.286, -124.239, 996.525],
        }
    }

    fn stock(self) -> &'static [u16] {
        match self {
            Trade::TransFender => &TRANSFENDER_STOCK,
            Trade::LocoLowCo => &LOCO_LOW_CO_STOCK,
            Trade::WheelArchAngels => &WHEEL_ARCH_ANGELS_STOCK,
        }
    }

    /// Whether it takes a vehicle of `model`: the lowriders and the street racers have a shop of their own, the rest go to
    /// TransFender.
    fn takes(self, model: u16) -> bool {
        match self {
            Trade::LocoLowCo => LOWRIDERS.contains(&model),
            Trade::WheelArchAngels => STREET_RACERS.contains(&model),
            Trade::TransFender => !LOWRIDERS.contains(&model) && !STREET_RACERS.contains(&model),
        }
    }

    /// Where the camera stands for a vehicle in it and what it looks at, for a part of `kind`; None for the whole vehicle.
    pub(crate) fn camera(self, kind: Option<usize>) -> ([f32; 3], [f32; 3]) {
        let views = match self {
            Trade::TransFender => &TRANSFENDER_CAMERAS,
            Trade::LocoLowCo => &LOCO_LOW_CO_CAMERAS,
            Trade::WheelArchAngels => &WHEEL_ARCH_ANGELS_CAMERAS,
        };
        let [x, y, z, look_x, look_y, look_z] = views[kind.map_or(0, |k| CAMERA_OF_KIND[k])];
        ([x, y, z], [look_x, look_y, look_z])
    }
}

/// One mod shop on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ModShop {
    pub trade: Trade,
    /// The game garage whose door it has.
    pub garage: u32,
    /// Where a vehicle stops to go in, on the garage's floor.
    pub entrance: [f32; 3],
    /// Where a vehicle faces when it comes out, degrees.
    pub exit_heading: f32,
}

/// How far from the entrance a vehicle may stop, along x and along y, and how high above the floor its middle may be.
const ENTRANCE_REACH: f32 = 4.0;
const ENTRANCE_HEIGHT: f32 = 4.0;
/// Where a vehicle in a mod shop faces, degrees.
pub(crate) const INSIDE_HEADING: f32 = 90.0;

pub(crate) const MOD_SHOPS: [ModShop; 5] = [
    ModShop {
        trade: Trade::TransFender,
        garage: 10,
        entrance: [1042.012, -1019.927, 31.127],
        exit_heading: 0.0,
    },
    ModShop {
        trade: Trade::TransFender,
        garage: 18,
        entrance: [-1935.528, 247.029, 33.487],
        exit_heading: 0.0,
    },
    ModShop {
        trade: Trade::TransFender,
        garage: 33,
        entrance: [2387.075, 1050.511, 9.844],
        exit_heading: 0.0,
    },
    ModShop {
        trade: Trade::LocoLowCo,
        garage: 7,
        entrance: [2645.112, -2045.745, 12.681],
        exit_heading: 180.0,
    },
    ModShop {
        trade: Trade::WheelArchAngels,
        garage: 15,
        entrance: [-2723.845, 217.804, 3.497],
        exit_heading: 90.0,
    },
];

impl ModShop {
    pub(crate) fn holds(&self, pos: [f32; 3]) -> bool {
        (pos[0] - self.entrance[0]).abs() <= ENTRANCE_REACH
            && (pos[1] - self.entrance[1]).abs() <= ENTRANCE_REACH
            && (0.0..=ENTRANCE_HEIGHT).contains(&(pos[2] - self.entrance[2]))
    }
}

/// A Pay'n'Spray: the garage with its door, and its box: a corner of its floor, the two corners next to that one and the
/// height of its ceiling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SprayGarage {
    pub garage: u32,
    corner: [f32; 3],
    along: [f32; 2],
    across: [f32; 2],
    top: f32,
}

#[rustfmt::skip]
pub(crate) const SPRAY_GARAGES: [SprayGarage; 10] = [
    SprayGarage { garage: 8, corner: [2056.6, -1835.9, 12.5443], along: [2071.3, -1835.9], across: [2056.6, -1826.97], top: 18.5443 },
    SprayGarage { garage: 11, corner: [1021.81, -1018.71, 30.9081], along: [1021.81, -1029.53], across: [1027.93, -1018.71], top: 36.9081 },
    SprayGarage { garage: 12, corner: [491.103, -1747.55, 9.45516], along: [492.717, -1735.77], across: [481.972, -1746.3], top: 17.565 },
    SprayGarage { garage: 19, corner: [-1908.93, 292.353, 40.0413], along: [-1908.93, 277.989], across: [-1900.11, 292.353], top: 45.539 },
    SprayGarage { garage: 27, corner: [-2430.13, 1013.71, 49.3413], along: [-2421.2, 1013.71], across: [-2430.13, 1027.76], top: 55.3413 },
    SprayGarage { garage: 32, corner: [2389.6, 1483.26, 9.81843], along: [2398.11, 1483.26], across: [2389.6, 1497.84], top: 15.6841 },
    SprayGarage { garage: 36, corner: [1968.23, 2157.88, 9.59696], along: [1983.32, 2157.88], across: [1968.23, 2167.03], top: 16.2367 },
    SprayGarage { garage: 40, corner: [-1424.11, 2576.61, 54.8156], along: [-1416.85, 2576.61], across: [-1424.11, 2590.84], top: 60.8747 },
    SprayGarage { garage: 41, corner: [-103.636, 1112.42, 18.7017], along: [-96.3613, 1112.42], across: [-103.636, 1125.79], top: 24.5489 },
    SprayGarage { garage: 47, corner: [715.806, -462.403, 14.9635], along: [724.293, -462.403], across: [715.806, -447.29], top: 21.4398 },
];

/// A place on the map that serves a vehicle which stops there: an index into `MOD_SHOPS` or `SPRAY_GARAGES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShopPlace {
    ModShop(usize),
    Spray(usize),
}

impl ShopPlace {
    /// Its name in the Lua API.
    pub(crate) fn key(self) -> &'static str {
        match self {
            ShopPlace::ModShop(shop) => MOD_SHOPS[shop].trade.key(),
            ShopPlace::Spray(_) => "pay_n_spray",
        }
    }

    pub(crate) fn holds(self, pos: [f32; 3], heading: f32) -> bool {
        match self {
            ShopPlace::ModShop(shop) => MOD_SHOPS[shop].holds(pos),
            ShopPlace::Spray(garage) => SPRAY_GARAGES[garage].holds(pos, heading),
        }
    }
}

/// How far in front of and behind its middle a vehicle must be inside a garage before the door closes on it.
const SPRAY_VEHICLE_HALF_LENGTH: f32 = 2.0;

impl SprayGarage {
    fn contains(&self, x: f32, y: f32, z: f32) -> bool {
        let within = |to: [f32; 2]| {
            let side = [to[0] - self.corner[0], to[1] - self.corner[1]];
            let share = ((x - self.corner[0]) * side[0] + (y - self.corner[1]) * side[1])
                / (side[0] * side[0] + side[1] * side[1]);
            (0.0..=1.0).contains(&share)
        };
        (self.corner[2]..=self.top).contains(&z) && within(self.along) && within(self.across)
    }

    /// Whether a vehicle at `pos` with `heading` (degrees) stands inside, both ends of it.
    pub(crate) fn holds(&self, pos: [f32; 3], heading: f32) -> bool {
        let (sin, cos) = heading.to_radians().sin_cos();
        [SPRAY_VEHICLE_HALF_LENGTH, -SPRAY_VEHICLE_HALF_LENGTH]
            .into_iter()
            .all(|d| self.contains(pos[0] - sin * d, pos[1] + cos * d, pos[2]))
    }
}

/// The game's prices: a new color in a mod shop, a paintjob, and a Pay'n'Spray.
pub(crate) const COLOR_PRICE: u32 = 150;
pub(crate) const PAINTJOB_PRICE: u32 = 500;
pub(crate) const RESPRAY_PRICE: u32 = 100;

/// The kinds of parts in the order the shops list them, each with its heading.
pub(crate) const SECTIONS: [(usize, &str); 17] = [
    (12, "Wheels"),
    (3, "Side skirts"),
    (7, "Roof"),
    (13, "Exhausts"),
    (8, "Nitro"),
    (2, "Spoilers"),
    (0, "Hood"),
    (1, "Vents"),
    (14, "Front bumper"),
    (15, "Rear bumper"),
    (6, "Lights"),
    (4, "Front bullbars"),
    (5, "Rear bullbars"),
    (16, "Misc"),
    (9, "Hydraulics"),
    (10, "Car stereo"),
    (11, "Other"),
];

const LOWRIDERS: [u16; 8] = [412, 534, 535, 536, 566, 567, 575, 576];
const STREET_RACERS: [u16; 6] = [558, 559, 560, 561, 562, 565];

/// The vehicles no Pay'n'Spray takes: the police and army ones, the buses, the fire truck, the ambulance and the
/// articulated trailer, besides the bicycles.
const UNSPRAYABLE: [u16; 17] = [
    407, 416, 427, 430, 431, 432, 433, 435, 437, 490, 523, 528, 596, 597, 598, 599, 601,
];

/// Whether a Pay'n'Spray takes a vehicle of `model`.
pub(crate) fn sprayable(model: u16) -> bool {
    !crate::vehicle_models::is_bicycle(model) && !UNSPRAYABLE.contains(&model)
}

/// Why a mod shop turns a vehicle away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TurnAway {
    /// Another shop takes it.
    Elsewhere,
    /// No shop has a part for it.
    Unmoddable,
}

/// The parts `trade` sells for a vehicle of game model `model` that `fits` takes, in the order of their ids, or why it
/// sells none.
pub(crate) fn parts_for(trade: Trade, model: u16, fits: impl Fn(u16) -> bool) -> Result<Vec<u16>, TurnAway> {
    if !vehicle_tuning::has_own_parts(model) {
        return Err(TurnAway::Unmoddable);
    }
    if !trade.takes(model) {
        return Err(TurnAway::Elsewhere);
    }
    Ok(trade.stock().iter().copied().filter(|&c| fits(c)).collect())
}

/// The name and the price of part `component` in the shops, None for one they do not sell on its own (the other side of a
/// pair).
pub(crate) fn part(component: u16) -> Option<(&'static str, u32)> {
    PARTS
        .binary_search_by_key(&component, |&(id, _, _)| id)
        .ok()
        .map(|i| (PARTS[i].1, PARTS[i].2))
}

/// The names of the colors, by color index.
pub(crate) fn color_names() -> &'static [&'static str] {
    &COLOR_NAMES
}

/// A pair of colors a vehicle of game model `model` comes in, other than `now` while there is another; `draw(n)` picks a
/// number below `n`.
pub(crate) fn respray(model: u16, now: [u8; 2], mut draw: impl FnMut(usize) -> usize) -> [u8; 2] {
    let pairs = MODEL_COLORS
        .binary_search_by_key(&model, |&(m, _)| m)
        .map_or(&[][..], |i| MODEL_COLORS[i].1);
    let others: Vec<[u8; 2]> = pairs.iter().map(|&(a, b)| [a, b]).filter(|&p| p != now).collect();
    if others.is_empty() {
        // A model of one color pair, or of none in the data, takes any paint.
        let mut any = || draw(COLOR_NAMES.len()) as u8;
        return [any(), any()];
    }
    others[draw(others.len())]
}

// The view of each part kind (index = kind) in the tables below; 0 is the whole vehicle.
const CAMERA_OF_KIND: [usize; 17] = [4, 4, 3, 2, 8, 9, 7, 6, 10, 11, 11, 0, 1, 5, 12, 13, 14];

// As the game's script has them, those of Wheel Arch Angels lower by as much as its visible floor lies under the one
// the script counts on.
// Camera and the point it looks at: whole vehicle, wheels, side skirts, spoiler, hood, exhaust, roof, lights, front
// bullbar, rear bullbar, nitro, paint (with hydraulics and stereo), front bumper, rear bumper, misc.
#[rustfmt::skip]
const TRANSFENDER_CAMERAS: [[f32; 6]; 15] = [
    [612.767, 0.57, 1002.114, 613.666, 0.164, 1001.951],
    [614.438, -4.576, 1000.632, 614.98, -3.738, 1000.565],
    [615.667, -4.542, 1000.27, 616.239, -3.743, 1000.452],
    [618.187, -5.388, 1002.423, 618.481, -4.49, 1002.097],
    [613.535, -1.792, 1002.526, 614.406, -1.795, 1002.035],
    [621.37, -1.31, 1000.11, 604.0, -7.0, 1001.0],
    [613.67, -1.479, 1002.232, 614.647, -1.531, 1002.027],
    [612.612, -1.765, 1001.3, 613.567, -1.63, 1001.036],
    [611.612, -1.485, 1001.777, 612.603, -1.507, 1001.642],
    [621.48, -3.495, 1000.33, 620.591, -3.05, 1000.435],
    [622.596, -2.014, 1003.019, 621.766, -2.017, 1002.462],
    [612.767, 0.57, 1002.114, 613.666, 0.164, 1001.951],
    [611.612, -1.485, 1001.777, 612.603, -1.507, 1001.642],
    [621.48, -3.495, 1000.33, 620.591, -3.05, 1000.435],
    [613.584, -0.713, 1002.031, 614.562, -0.84, 1001.862],
];

#[rustfmt::skip]
const LOCO_LOW_CO_CAMERAS: [[f32; 6]; 15] = [
    [611.92, -71.983, 998.987, 612.818, -72.38, 998.797],
    [613.505, -77.61, 997.677, 614.004, -76.753, 997.802],
    [616.065, -77.465, 998.157, 616.652, -76.69, 997.924],
    [617.662, -77.58, 998.585, 618.012, -76.679, 998.329],
    [612.339, -74.645, 998.718, 613.331, -74.593, 998.606],
    [620.776, -76.608, 997.237, 620.051, -75.949, 997.438],
    [615.755, -77.977, 999.347, 616.099, -77.105, 999.0],
    [612.114, -74.496, 997.782, 613.111, -74.454, 997.711],
    [612.114, -74.496, 997.782, 613.111, -74.454, 997.711],
    [620.846, -76.877, 997.351, 620.213, -76.111, 997.463],
    [621.041, -74.946, 998.933, 620.076, -74.953, 998.673],
    [612.258, -72.185, 998.882, 613.129, -72.67, 998.796],
    [612.114, -74.496, 997.782, 613.111, -74.454, 997.711],
    [620.776, -76.608, 997.237, 620.051, -75.949, 997.438],
    [612.114, -74.496, 997.782, 613.111, -74.454, 997.711],
];

#[rustfmt::skip]
const WHEEL_ARCH_ANGELS_CAMERAS: [[f32; 6]; 15] = [
    [611.294, -121.253, 998.564, 612.06, -121.797, 998.223],
    [612.551, -126.877, 997.205, 613.169, -126.092, 997.162],
    [612.551, -126.877, 997.205, 613.169, -126.092, 997.162],
    [615.771, -126.883, 998.317, 616.112, -125.981, 998.05],
    [610.869, -123.946, 998.359, 611.82, -123.847, 998.067],
    [618.915, -125.908, 996.797, 618.078, -125.365, 996.856],
    [611.69, -124.134, 998.487, 612.664, -124.0, 998.302],
    [611.137, -124.28, 997.662, 612.136, -124.23, 997.678],
    [610.821, -126.015, 996.862, 611.626, -125.423, 996.848],
    [619.001, -126.195, 996.974, 618.342, -125.443, 996.991],
    [617.813, -126.81, 999.178, 617.337, -126.101, 998.658],
    [611.294, -121.253, 998.564, 612.06, -121.797, 998.223],
    [611.384, -122.433, 996.959, 612.226, -122.972, 996.966],
    [618.915, -125.908, 996.797, 618.078, -125.365, 996.856],
    [611.294, -121.253, 998.564, 612.06, -121.797, 998.223],
];

#[rustfmt::skip]
const PARTS: [(u16, &str, u32); 170] = [
    (1000, "Pro", 400), (1001, "Win", 550), (1002, "Drag", 200), (1003, "Alpha", 250), (1004, "Champ Scoop", 100),
    (1005, "Fury Scoop", 150), (1006, "Roof Scoop", 80), (1007, "Side Skirt", 500), (1008, "5x Nitrous", 500),
    (1009, "2x Nitrous", 200), (1010, "10x Nitrous", 1000), (1011, "Race Scoop", 220), (1012, "Worx Scoop", 250),
    (1013, "Round Fog Lamp", 100), (1014, "Champ", 400), (1015, "Race", 500), (1016, "Worx", 200),
    (1017, "Side Skirt", 500), (1018, "Upswept Exhaust", 350), (1019, "Twin Exhaust", 300),
    (1020, "Large Exhaust", 250), (1021, "Medium Exhaust", 200), (1022, "Small Exhaust", 150), (1023, "Fury", 350),
    (1024, "Square Fog Lamp", 50), (1025, "Off Road Wheel", 1000), (1026, "Alien Side Skirts", 480),
    (1028, "Alien Exhaust", 770), (1029, "X-Flow Exhaust", 680), (1031, "X-Flow Side Skirts", 370),
    (1032, "Alien Roof Vent", 170), (1033, "X-Flow Roof Vent", 120), (1034, "Alien Exhaust", 790),
    (1035, "X-Flow Roof Vent", 150), (1036, "Alien Side Skirts", 500), (1037, "X-Flow Exhaust", 690),
    (1038, "Alien Roof Vent", 190), (1039, "X-Flow Side Skirts", 390), (1042, "Chrome Strips", 1000),
    (1043, "Slamin Exhaust", 500), (1044, "Chromer Exhaust", 500), (1045, "X-Flow Exhaust", 510),
    (1046, "Alien Exhaust", 710), (1047, "Alien Side Skirts", 670), (1048, "X-Flow Skirts", 530),
    (1049, "Alien Spoiler", 810), (1050, "X-Flow Spoiler", 620), (1053, "X-Flow Roof Vent", 130),
    (1054, "Alien Roof Vent", 210), (1055, "Alien Roof Vent", 230), (1056, "Alien Side Skirts", 520),
    (1057, "X-Flow Side Skirts", 430), (1058, "Alien Spoiler", 620), (1059, "X-Flow Exhaust", 720),
    (1060, "X-Flow Spoiler", 530), (1061, "X-Flow Roof Vent", 180), (1064, "Alien Exhaust", 830),
    (1065, "Alien Exhaust", 850), (1066, "X-Flow Exhaust", 750), (1067, "Alien Roof Vent", 250),
    (1068, "X-Flow Roof Vent", 200), (1069, "Alien Side Skirts", 550), (1070, "X-Flow Skirts", 450),
    (1073, "Shadow", 1100), (1074, "Mega", 1030), (1075, "Rimshine", 980), (1076, "Wires", 1560),
    (1077, "Classic", 1620), (1078, "Twist", 1200), (1079, "Cutter", 1030), (1080, "Switch", 900),
    (1081, "Grove", 1230), (1082, "Import", 820), (1083, "Dollar", 1560), (1084, "Trance", 1350),
    (1085, "Atomic", 770), (1086, "Bass Boost", 100), (1087, "Hydraulics", 1500), (1088, "Alien Roof Vent", 150),
    (1089, "X-Flow Exhaust", 650), (1090, "Alien Side Skirts", 450), (1091, "X-Flow Roof Vent", 100),
    (1092, "Alien Exhaust", 750), (1093, "X-Flow Side Skirts", 350), (1096, "Ahab", 1000), (1097, "Virtual", 620),
    (1098, "Access", 1140), (1100, "Chrome Grill", 940), (1103, "Convertible Roof", 3250),
    (1104, "Chromer Exhaust", 1610), (1105, "Slamin Exhaust", 1540), (1106, "Chrome Arches", 780),
    (1108, "Chrome Strips", 780), (1109, "Chromer Bullbar", 1610), (1110, "Slamin Bullbar", 1540),
    (1113, "Chromer Exhaust", 3340), (1114, "Slamin Exhaust", 3250), (1115, "Chromer Bullbar", 2130),
    (1116, "Slamin Bullbar", 2050), (1117, "Chromer Bumper", 2040), (1118, "Chrome Trim", 780),
    (1119, "Wheelcovers", 940), (1122, "Chrome Flames", 780), (1123, "Chrome Bars", 860),
    (1125, "Chrome Lights", 1120), (1126, "Chromer Exhaust", 3340), (1127, "Slamin Exhaust", 3250),
    (1128, "Vinyl Hardtop", 3340), (1129, "Chromer Exhaust", 1650), (1130, "Hardtop", 3380),
    (1131, "Softtop", 3290), (1132, "Slamin Exhaust", 1590), (1133, "Chrome Strips", 830),
    (1134, "Chrome Strip", 800), (1135, "Slamin Exhaust", 1500), (1136, "Chromer Exhaust", 1000),
    (1138, "Alien Spoiler", 580), (1139, "X-Flow Spoiler", 470), (1140, "X-Flow Rear Bumper", 870),
    (1141, "Alien Rear Bumper", 980), (1143, "Oval Hood Vent", 150), (1145, "Square Hood Vent", 100),
    (1146, "X-Flow Spoiler", 490), (1147, "Alien Spoiler", 600), (1148, "X-Flow Rear Bumper", 890),
    (1149, "Alien Rear Bumper", 1000), (1150, "Alien Rear Bumper", 1090), (1151, "X-Flow Rear Bumper", 840),
    (1152, "X-Flow Front Bumper", 910), (1153, "Alien Front Bumper", 1200), (1154, "Alien Rear Bumper", 1030),
    (1155, "Alien Front Bumper", 1030), (1156, "X-Flow Rear Bumper", 920), (1157, "X-Flow Front Bumper", 930),
    (1158, "X-Flow Spoiler", 550), (1159, "Alien Rear Bumper", 1050), (1160, "Alien Front Bumper", 1050),
    (1161, "X-Flow Rear Bumper", 950), (1162, "Alien Spoiler", 650), (1163, "X-Flow Spoiler", 450),
    (1164, "Alien Spoiler", 550), (1165, "X-Flow Front Bumper", 850), (1166, "Alien Front Bumper", 950),
    (1167, "X-Flow Rear Bumper", 850), (1168, "Alien Rear Bumper", 950), (1169, "Alien Front Bumper", 970),
    (1170, "X-Flow Front Bumper", 880), (1171, "Alien Front Bumper", 990), (1172, "X-Flow Front Bumper", 900),
    (1173, "X-Flow Front Bumper", 950), (1174, "Chromer Bumper", 1000), (1175, "Slamin Bumper", 900),
    (1176, "Chromer Bumper", 1000), (1177, "Slamin Bumper", 900), (1178, "Slamin Bumper", 2050),
    (1179, "Chromer Bumper", 2150), (1180, "Chromer Bumper", 2130), (1181, "Slamin Bumper", 2050),
    (1182, "Chromer Bumper", 2130), (1183, "Slamin Bumper", 2040), (1184, "Chromer Bumper", 2150),
    (1185, "Slamin Bumper", 2040), (1186, "Slamin Bumper", 2095), (1187, "Chromer Bumper", 2175),
    (1188, "Slamin Bumper", 2080), (1189, "Chromer Bumper", 2200), (1190, "Slamin Bumper", 1200),
    (1191, "Chromer Bumper", 1040), (1192, "Chromer Bumper", 940), (1193, "Slamin Bumper", 1100),
];

#[rustfmt::skip]
const TRANSFENDER_STOCK: [u16; 39] = [
    1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 1015, 1016, 1017,
    1018, 1019, 1020, 1021, 1022, 1023, 1024, 1025, 1074, 1076, 1078, 1081, 1082, 1085, 1086, 1087, 1096, 1097,
    1098, 1143, 1145,
];

#[rustfmt::skip]
const LOCO_LOW_CO_STOCK: [u16; 66] = [
    1008, 1009, 1010, 1042, 1043, 1044, 1075, 1076, 1077, 1078, 1079, 1083, 1084, 1086, 1087, 1097, 1098, 1100,
    1103, 1104, 1105, 1106, 1108, 1109, 1110, 1113, 1114, 1115, 1116, 1117, 1118, 1119, 1122, 1123, 1125, 1126,
    1127, 1128, 1129, 1130, 1131, 1132, 1133, 1134, 1135, 1136, 1174, 1175, 1176, 1177, 1178, 1179, 1180, 1181,
    1182, 1183, 1184, 1185, 1186, 1187, 1188, 1189, 1190, 1191, 1192, 1193,
];

#[rustfmt::skip]
const WHEEL_ARCH_ANGELS_STOCK: [u16; 89] = [
    1002, 1003, 1008, 1009, 1010, 1026, 1028, 1029, 1031, 1032, 1033, 1034, 1035, 1036, 1037, 1038, 1039, 1045,
    1046, 1047, 1048, 1049, 1050, 1053, 1054, 1055, 1056, 1057, 1058, 1059, 1060, 1061, 1064, 1065, 1066, 1067,
    1068, 1069, 1070, 1073, 1074, 1075, 1077, 1079, 1080, 1081, 1082, 1083, 1085, 1086, 1087, 1088, 1089, 1090,
    1091, 1092, 1093, 1138, 1139, 1140, 1141, 1146, 1147, 1148, 1149, 1150, 1151, 1152, 1153, 1154, 1155, 1156,
    1157, 1158, 1159, 1160, 1161, 1162, 1163, 1164, 1165, 1166, 1167, 1168, 1169, 1170, 1171, 1172, 1173,
];

#[rustfmt::skip]
const COLOR_NAMES: [&str; 127] = [
    "Black", "White", "Police car blue", "Cherry red", "Midnight blue", "Temple curtain purple", "Taxi yellow",
    "Striking blue", "Light blue grey", "Hoods", "Saxony blue", "Concord blue", "Jasper green", "Pewter gray",
    "Frost white", "Silver stone", "Rio red", "Torino red pearl", "Formula red", "Honey beige", "Mariner blue",
    "Blaze red", "Classic red", "Winning silver", "Steel gray", "Shadow silver", "Silver stone", "Warm grey",
    "Harbor blue", "Porcelain silver", "Mellow burgundy", "Graceful red", "Currant blue", "Gray", "Arctic white",
    "Anthracite gray", "Black", "Dark green", "Seafoam", "Diamond blue", "Biston brown", "Desert taupe",
    "Garnet red", "Desert red", "Green", "Cabernet red", "Light ivory", "Pueblo beige", "Smoke silver",
    "Astra silver", "Ascot gray", "Agate green", "Petrol blue green", "Surf blue", "Nautical blue", "Woodrose",
    "Crystal blue", "Bisque", "Currant red", "Light crystal blue", "Light titanium", "Race yellow",
    "Bright currant red", "Clear crystal blue", "Silver", "Pastel alabaster", "Mid currant red",
    "Medium regatta blue", "Oxford white", "Alabaster", "Electric currant red", "Spinnaker blue", "Dark titanium",
    "Pastel alabaster", "Medium cabernet", "Twilight blue", "Titanium", "Sandalwood", "Wild strawberry",
    "Ultra blue", "Vermilion", "Medium sandalwood", "Medium red", "Deep jewel green", "Medium woodrose",
    "Vermillion", "Green", "Bright blue", "Bright red", "Light champagne", "Silver", "Steel blue", "Medium gray",
    "Arctic pearl", "Nassau blue", "Medium sapphire blue", "Silver", "Light sapphire blue", "Malachite", "Flax",
    "Medium maui blue", "Dark sapphire blue", "Copper beige", "Bright blue", "Medium flax", "Medium gray",
    "Bright blue", "Light driftwood", "Blue", "Steel gray", "Light beechwood", "Slate gray", "Light sapphire blue",
    "Dark beechwood", "Torch red", "Bright red", "Medium sapphire blue", "Medium garnet red",
    "White diamond pearl", "Dark sable", "Antelope beige", "Brilliant red", "Gun metal", "Medium beechwood",
    "Brilliant red", "Bright blue", "Pink",
];

#[rustfmt::skip]
const MODEL_COLORS: [(u16, &[(u8, u8)]); 199] = [
    (400, &[(4, 1), (123, 1), (113, 1), (101, 1), (75, 1), (62, 1), (40, 1), (36, 1)]),
    (401, &[(41, 41), (47, 47), (52, 52), (66, 66), (74, 74), (87, 87), (91, 91), (113, 113)]),
    (402, &[(10, 10), (13, 13), (22, 22), (30, 30), (39, 39), (90, 90), (98, 98), (110, 110)]),
    (403, &[(36, 1), (37, 1), (30, 1), (28, 1), (25, 1), (40, 1), (101, 1), (113, 1)]),
    (404, &[(113, 39), (119, 50), (123, 92), (109, 100), (101, 101), (95, 105), (83, 110), (66, 25)]),
    (405, &[(11, 1), (24, 1), (36, 1), (40, 1), (75, 1), (91, 1), (123, 1), (4, 1)]),
    (406, &[(1, 1)]),
    (407, &[(3, 1)]),
    (408, &[(26, 26)]),
    (409, &[(1, 1)]),
    (410, &[(4, 1), (9, 1), (10, 1), (25, 1), (36, 1), (40, 1), (45, 1), (84, 1)]),
    (411, &[(12, 1), (64, 1), (123, 1), (116, 1), (112, 1), (106, 1), (80, 1), (75, 1)]),
    (412, &[(9, 1), (10, 8), (11, 1), (25, 8), (27, 1), (29, 8), (30, 1), (37, 8)]),
    (413, &[(87, 1), (88, 1), (91, 1), (105, 1), (109, 1), (119, 1), (4, 1), (25, 1)]),
    (414, &[(25, 1), (28, 1), (43, 1), (67, 1), (72, 1), (9, 1), (95, 1), (24, 1)]),
    (415, &[(20, 1), (25, 1), (36, 1), (40, 1), (62, 1), (75, 1), (92, 1), (0, 1)]),
    (416, &[(1, 3)]),
    (418, &[(119, 119), (114, 114), (108, 108), (95, 95), (81, 81), (61, 61), (41, 41)]),
    (419, &[(45, 75), (47, 76), (33, 75), (13, 76), (54, 75), (69, 76), (59, 75), (87, 76)]),
    (420, &[(6, 1)]),
    (421, &[(4, 1), (13, 1), (25, 1), (30, 1), (36, 1), (40, 1), (75, 1), (95, 1)]),
    (422, &[(96, 25), (97, 25), (101, 25), (111, 31), (113, 36), (83, 57), (67, 59)]),
    (423, &[(1, 16), (1, 56), (1, 17), (1, 53), (1, 5), (1, 35)]),
    (424, &[(1, 0), (2, 2), (3, 2), (3, 6), (6, 16), (15, 30), (24, 53), (35, 61)]),
    (425, &[(43, 0)]),
    (426, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (427, &[(0, 1)]),
    (428, &[(4, 75)]),
    (429, &[(12, 12), (13, 13), (14, 14), (1, 2), (2, 1), (1, 3), (3, 1), (10, 10)]),
    (430, &[(46, 26)]),
    (431, &[(71, 59), (75, 59), (92, 72), (47, 74), (55, 83), (59, 83), (71, 87), (82, 87)]),
    (432, &[(43, 0)]),
    (433, &[(43, 0)]),
    (434, &[(1, 1), (12, 12), (2, 2), (6, 6), (4, 4), (46, 46), (53, 53)]),
    (435, &[(1, 1)]),
    (436, &[(83, 1), (87, 1), (92, 1), (95, 1), (109, 1), (119, 45), (11, 1)]),
    (437, &[(54, 7), (79, 7), (87, 7), (95, 16), (98, 20), (105, 20), (123, 20), (125, 21)]),
    (438, &[(6, 76)]),
    (439, &[(57, 8), (8, 17), (43, 21), (54, 38), (67, 8), (37, 78), (65, 79), (25, 78)]),
    (440, &[(34, 34), (32, 32), (20, 20), (110, 110), (66, 66), (84, 84), (118, 118), (121, 121)]),
    (441, &[(2, 96), (79, 42), (82, 54), (67, 86), (126, 96), (70, 96), (110, 54), (67, 98)]),
    (442, &[(0, 0), (11, 105), (25, 109), (36, 0), (40, 36), (75, 36), (0, 36), (0, 109)]),
    (443, &[(4, 1), (20, 1), (24, 1), (25, 1), (36, 1), (40, 1), (54, 1), (84, 1)]),
    (444, &[(32, 36), (32, 42), (32, 53), (32, 66), (32, 14), (32, 32)]),
    (445, &[(34, 34), (35, 35), (37, 37), (39, 39), (41, 41), (43, 43), (45, 45), (47, 47)]),
    (446, &[(0, 0), (1, 5), (3, 3), (1, 22), (1, 35), (1, 44), (1, 53), (1, 57)]),
    (447, &[(75, 2)]),
    (448, &[(3, 6)]),
    (449, &[(1, 74)]),
    (450, &[(1, 1)]),
    (451, &[(123, 123), (125, 125), (36, 36), (16, 16), (18, 18), (46, 46), (61, 61), (75, 75)]),
    (452, &[(1, 3), (1, 5), (1, 16), (1, 22), (1, 35), (1, 44), (1, 53), (1, 57)]),
    (453, &[(56, 56)]),
    (454, &[(26, 26)]),
    (455, &[(84, 15), (84, 58), (84, 31), (32, 74), (43, 31), (1, 31), (77, 31)]),
    (456, &[(84, 63), (91, 63), (102, 65), (105, 72), (110, 93), (121, 93), (12, 95), (23, 1)]),
    (457, &[(58, 1), (2, 1), (63, 1), (18, 1), (32, 1), (45, 1), (13, 1), (34, 1)]),
    (458, &[(91, 1), (101, 1), (109, 1), (113, 1), (4, 1), (25, 1), (30, 1), (36, 1)]),
    (459, &[(26, 26), (28, 28), (44, 44), (51, 51), (57, 57), (72, 72), (106, 106), (112, 112)]),
    (460, &[(1, 3), (1, 9), (1, 18), (1, 30), (17, 23), (46, 23), (46, 32), (57, 34)]),
    (461, &[(36, 1), (37, 1), (43, 1), (53, 1), (61, 1), (75, 1), (79, 1), (88, 1)]),
    (462, &[(12, 12), (13, 13), (14, 14), (1, 2), (2, 1), (1, 3), (3, 1), (10, 10)]),
    (463, &[(79, 79), (84, 84), (7, 7), (11, 11), (19, 19), (22, 22), (36, 36), (53, 53)]),
    (464, &[(14, 75)]),
    (465, &[(14, 75)]),
    (466, &[(67, 76), (68, 76), (78, 76), (2, 76), (16, 76), (18, 76), (25, 76), (45, 88)]),
    (467, &[(51, 1), (58, 8), (60, 1), (68, 8), (2, 1), (13, 8), (22, 1), (36, 8)]),
    (468, &[(6, 6), (46, 46), (53, 53), (3, 3)]),
    (469, &[(1, 3)]),
    (470, &[(86, 0)]),
    (471, &[(120, 117), (103, 111), (120, 114), (74, 91), (120, 112), (74, 83), (120, 113), (66, 71)]),
    (472, &[(56, 15), (56, 53)]),
    (473, &[(56, 15), (56, 53)]),
    (474, &[(97, 1), (81, 1), (105, 1), (110, 1), (91, 1), (74, 1), (84, 1), (83, 1)]),
    (475, &[(2, 39), (9, 39), (17, 1), (21, 1), (33, 0), (37, 0), (41, 29), (56, 29)]),
    (476, &[(6, 7), (7, 6), (1, 6), (89, 91), (119, 117), (103, 102), (77, 87), (71, 77)]),
    (477, &[(92, 1), (94, 1), (101, 1), (121, 1), (0, 1), (22, 1), (36, 1), (75, 1)]),
    (478, &[(72, 1), (66, 1), (59, 1), (45, 1), (40, 1), (39, 1), (35, 1), (20, 1)]),
    (479, &[(27, 36), (59, 36), (60, 35), (55, 41), (54, 31), (49, 23), (45, 32), (40, 29)]),
    (480, &[(73, 45), (12, 12), (2, 2), (6, 6), (4, 4), (46, 46), (53, 53)]),
    (481, &[(1, 1), (3, 3), (6, 6), (46, 46), (65, 9), (14, 1), (12, 9), (26, 1)]),
    (482, &[(41, 41), (48, 48), (52, 52), (64, 64), (71, 71), (85, 85), (10, 10), (62, 62)]),
    (483, &[(1, 31), (1, 20), (1, 5), (0, 6), (3, 6), (16, 0), (17, 0)]),
    (484, &[(12, 35), (50, 32), (40, 26), (66, 36)]),
    (485, &[(1, 73), (1, 74), (1, 75), (1, 76), (1, 77), (1, 78), (1, 79)]),
    (486, &[(1, 1)]),
    (487, &[(26, 14), (29, 42), (26, 57), (54, 29), (26, 3), (3, 29), (12, 39), (74, 35)]),
    (488, &[(2, 26), (2, 29)]),
    (489, &[(13, 118), (14, 123), (120, 123), (112, 120), (84, 110), (76, 102)]),
    (490, &[(0, 0)]),
    (491, &[(40, 65), (71, 72), (52, 66), (64, 72), (30, 72), (60, 72)]),
    (492, &[(30, 26), (77, 26), (81, 27), (24, 55), (28, 56), (49, 59), (52, 69), (71, 107)]),
    (493, &[(36, 13)]),
    (494, &[(36, 117), (36, 13), (42, 30), (42, 33), (54, 36), (75, 79), (92, 101), (98, 109)]),
    (495, &[(123, 124), (119, 122), (118, 117), (116, 115), (114, 108), (101, 106), (88, 99), (5, 6)]),
    (496, &[(74, 72), (66, 72), (53, 56), (37, 19), (22, 22), (20, 20), (9, 14), (0, 0)]),
    (497, &[(0, 1)]),
    (498, &[(11, 123), (13, 120), (20, 117), (24, 112), (27, 107), (36, 105), (37, 107), (43, 93)]),
    (499, &[(109, 25), (109, 32), (112, 32), (10, 32), (30, 44), (32, 52), (84, 66), (84, 69)]),
    (500, &[(75, 84), (40, 84), (40, 110), (28, 119), (25, 119), (21, 119), (13, 119), (4, 119)]),
    (501, &[(14, 75)]),
    (502, &[(7, 94), (36, 88), (51, 75), (53, 75), (58, 67), (75, 67), (75, 61), (79, 62)]),
    (503, &[(83, 66), (87, 74), (87, 75), (98, 83), (101, 100), (103, 101), (117, 116), (123, 36)]),
    (504, &[(51, 39), (57, 38), (45, 29), (34, 9), (65, 9), (14, 1), (12, 9), (26, 1)]),
    (505, &[(13, 118), (14, 123), (120, 123), (112, 120), (84, 110), (76, 102)]),
    (506, &[(3, 3), (6, 6), (7, 7), (52, 52), (76, 76)]),
    (507, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (508, &[(1, 1)]),
    (509, &[(7, 1), (74, 1), (61, 1), (16, 1), (25, 1), (30, 1), (36, 1), (53, 1)]),
    (510, &[(43, 43), (46, 46), (39, 39), (28, 28), (16, 16), (6, 6), (5, 5), (2, 2)]),
    (511, &[(3, 90), (4, 90), (7, 68), (8, 66), (12, 60), (27, 97), (34, 51), (37, 51)]),
    (512, &[(17, 39), (15, 123), (32, 112), (45, 88), (52, 71), (57, 67), (61, 96), (96, 96)]),
    (513, &[(38, 51), (21, 36), (21, 34), (30, 34), (54, 34), (55, 20), (48, 18), (51, 6)]),
    (514, &[(10, 1), (25, 1), (28, 1), (36, 1), (40, 1), (54, 1), (75, 1), (113, 1)]),
    (515, &[(13, 76), (24, 77), (63, 78), (42, 76), (54, 77), (39, 78), (11, 76), (62, 77)]),
    (516, &[(116, 1), (119, 1), (122, 1), (4, 1), (9, 1), (24, 1), (27, 1), (36, 1)]),
    (517, &[(37, 36), (36, 36), (40, 36), (43, 41), (47, 41), (51, 72), (54, 75), (55, 84)]),
    (518, &[(2, 39), (9, 39), (17, 1), (21, 1), (33, 0), (37, 0), (41, 29), (56, 29)]),
    (519, &[(1, 1)]),
    (521, &[(74, 74), (75, 13), (87, 118), (92, 3), (115, 118), (25, 118), (36, 0), (118, 118)]),
    (522, &[(3, 3), (3, 8), (6, 25), (7, 79), (8, 82), (36, 105), (39, 106), (51, 118)]),
    (524, &[(60, 24), (61, 27), (65, 31), (61, 61), (81, 35), (62, 61), (83, 66), (83, 64)]),
    (525, &[(1, 1), (17, 20), (18, 20), (22, 30), (36, 43), (44, 51), (52, 54)]),
    (526, &[(2, 39), (9, 39), (17, 1), (21, 1), (33, 0), (37, 0), (41, 29), (56, 29)]),
    (527, &[(52, 1), (53, 1), (66, 1), (75, 1), (76, 1), (81, 1), (95, 1), (109, 1)]),
    (529, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (530, &[(110, 1), (111, 1), (112, 1), (114, 1), (119, 1), (122, 1), (4, 1), (13, 1)]),
    (531, &[(2, 35), (36, 2), (51, 53), (91, 2), (11, 22), (40, 35)]),
    (533, &[(73, 1), (74, 1), (75, 1), (77, 1), (79, 1), (83, 1), (84, 1), (91, 1)]),
    (534, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (535, &[(3, 1), (28, 1), (31, 1), (55, 1), (66, 1), (97, 1), (123, 1), (118, 1)]),
    (536, &[(9, 1), (12, 1), (26, 96), (30, 96), (32, 1), (37, 1), (57, 96), (71, 96)]),
    (537, &[(1, 1)]),
    (538, &[(1, 1)]),
    (539, &[(96, 67), (86, 70), (79, 74), (70, 86), (61, 98), (75, 75), (75, 91)]),
    (540, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (541, &[(51, 1), (58, 8), (60, 1), (68, 8), (2, 1), (13, 8), (22, 1), (36, 8)]),
    (542, &[(13, 118), (24, 118), (31, 93), (32, 92), (45, 92), (113, 92), (119, 113), (122, 113)]),
    (543, &[(76, 8), (32, 8), (43, 8), (67, 8), (11, 11), (8, 90), (2, 2), (83, 13)]),
    (544, &[(3, 1)]),
    (545, &[(50, 1), (47, 1), (44, 96), (40, 96), (39, 1), (30, 1), (28, 96), (9, 96)]),
    (546, &[(62, 37), (78, 38), (2, 62), (3, 87), (2, 78), (113, 78), (119, 62), (7, 78)]),
    (547, &[(122, 1), (123, 1), (125, 1), (10, 1), (24, 1), (37, 1), (55, 1), (66, 1)]),
    (548, &[(1, 1)]),
    (549, &[(74, 39), (72, 39), (75, 39), (79, 39), (83, 36), (84, 36), (89, 35), (91, 35)]),
    (550, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (551, &[(67, 1), (72, 1), (75, 1), (83, 1), (91, 1), (101, 1), (109, 1), (20, 1)]),
    (552, &[(56, 56), (49, 49), (26, 124)]),
    (553, &[(38, 9), (55, 23), (61, 74), (71, 87), (91, 87), (98, 114), (102, 119), (111, 3)]),
    (554, &[(53, 32), (15, 32), (45, 32), (34, 30), (65, 32), (14, 32), (12, 32), (43, 32)]),
    (555, &[(51, 1), (58, 1), (60, 1), (68, 1), (2, 1), (13, 1), (22, 1), (36, 1)]),
    (556, &[(1, 1)]),
    (557, &[(1, 1)]),
    (558, &[(112, 1), (116, 1), (117, 1), (24, 1), (30, 1), (35, 1), (36, 1), (40, 1)]),
    (559, &[(51, 1), (58, 8), (60, 1), (68, 8), (2, 1), (13, 8), (22, 1), (36, 8)]),
    (560, &[(52, 39), (9, 39), (17, 1), (21, 1), (33, 0), (37, 0), (41, 29), (56, 29)]),
    (561, &[(57, 8), (8, 17), (43, 21), (54, 38), (67, 8), (37, 78), (65, 79), (25, 78)]),
    (562, &[(36, 1), (35, 1), (17, 1), (11, 1), (116, 1), (113, 1), (101, 1), (92, 1)]),
    (563, &[(1, 6)]),
    (565, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (566, &[(109, 1), (30, 8), (95, 1), (84, 8), (83, 1), (72, 8), (71, 1), (52, 8)]),
    (567, &[(97, 96), (88, 64), (90, 96), (93, 64), (99, 81), (102, 114), (114, 1)]),
    (568, &[(2, 39), (9, 39), (17, 1), (21, 1), (33, 0), (37, 0), (41, 29), (56, 29)]),
    (570, &[(1, 1)]),
    (571, &[(2, 35), (36, 2), (51, 53), (91, 2), (11, 22), (40, 35)]),
    (572, &[(94, 1), (101, 1), (116, 1), (117, 1), (4, 1), (25, 1), (30, 1), (37, 1)]),
    (573, &[(91, 38), (115, 43), (85, 6), (79, 7), (78, 8), (77, 18), (79, 18), (86, 24)]),
    (574, &[(26, 26)]),
    (575, &[(12, 1), (19, 96), (31, 64), (25, 96), (38, 1), (51, 96), (57, 1), (66, 96)]),
    (576, &[(67, 1), (68, 96), (72, 1), (74, 8), (75, 96), (76, 8), (79, 1), (84, 96)]),
    (577, &[(1, 3), (8, 7), (8, 10), (8, 16), (23, 31), (40, 44)]),
    (578, &[(1, 1)]),
    (579, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (580, &[(92, 92), (81, 81), (67, 67), (66, 66), (61, 61), (53, 53), (51, 51), (47, 47), (43, 43)]),
    (581, &[(54, 1), (58, 1), (66, 1), (72, 1), (75, 1), (87, 1), (101, 1), (36, 1)]),
    (582, &[(41, 10), (41, 20), (49, 11), (56, 123), (110, 113), (112, 116), (114, 118), (119, 101)]),
    (583, &[(1, 1)]),
    (584, &[(1, 1)]),
    (585, &[(37, 37), (42, 42), (53, 53), (62, 62), (7, 7), (10, 10), (11, 11), (15, 15)]),
    (586, &[(119, 1), (122, 1), (8, 1), (10, 1), (13, 1), (25, 1), (27, 1), (32, 1)]),
    (587, &[(36, 1), (40, 1), (43, 1), (53, 1), (72, 1), (75, 1), (95, 1), (101, 1)]),
    (588, &[(1, 1)]),
    (589, &[(37, 37), (31, 31), (23, 23), (22, 22), (7, 7), (124, 124), (114, 114), (112, 112)]),
    (591, &[(1, 1)]),
    (592, &[(1, 1)]),
    (593, &[(51, 1), (58, 8), (60, 1), (68, 8), (2, 1), (13, 8), (22, 1), (36, 8)]),
    (595, &[(112, 20)]),
    (596, &[(0, 1)]),
    (597, &[(0, 1)]),
    (598, &[(0, 1)]),
    (599, &[(0, 1)]),
    (600, &[(81, 8), (32, 8), (43, 8), (67, 8), (11, 11), (8, 90), (2, 2), (83, 13)]),
    (601, &[(1, 1)]),
    (602, &[(58, 1), (69, 1), (75, 77), (18, 1), (32, 1), (45, 45), (13, 1), (34, 1)]),
    (603, &[(58, 1), (69, 1), (75, 77), (18, 1), (32, 1), (45, 45), (13, 1), (34, 1)]),
    (604, &[(67, 76), (68, 76), (78, 76), (2, 76), (16, 76), (18, 76), (25, 76), (45, 88)]),
    (605, &[(61, 8), (32, 8), (43, 8), (67, 8), (11, 11), (8, 90), (2, 2), (83, 13)]),
    (608, &[(1, 1)]),
    (609, &[(36, 36)]),
];
