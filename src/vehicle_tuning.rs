//! The game's vehicle tuning catalogue, as the target game build loads it (carmods.dat), measured on that build:
//! the kind of each part and the other part of its pair, the wheel parts, each vehicle model's class and
//! own part list, and each model's paintjob count. The client checks a part against the same data before it puts it
//! on, so both sides apply one rule. A resource vehicle model (ADR 0079) takes its base's parts where it has the frames
//! they go on, and has paintjobs of its own.

use crate::protocol::{MAX_VEHICLE_COMPONENT, MIN_VEHICLE_COMPONENT};

/// The vehicle classes that take parts: automobile 0, monster truck 1, quad 2.
const MAX_PARTS_CLASS: u8 = 2;
/// Part kinds every car takes.
const SLOT_NITRO: u8 = 8;
const SLOT_HYDRAULICS: u8 = 9;
const SLOT_STEREO: u8 = 10;
const TAXIS: [u16; 2] = [420, 438];
/// The kinds of the nitro and hydraulics parts (index into a vehicle's parts).
pub(crate) const NITRO_KIND: usize = SLOT_NITRO as usize;
pub(crate) const HYDRAULICS_KIND: usize = SLOT_HYDRAULICS as usize;

fn part(component: u16) -> Option<(Option<u8>, Option<u16>)> {
    let idx = usize::from(component.checked_sub(MIN_VEHICLE_COMPONENT)?);
    (component <= MAX_VEHICLE_COMPONENT)
        .then(|| PARTS.get(idx).copied())
        .flatten()
}

fn model(vehicle_model: u16) -> Option<(u8, &'static [u16])> {
    MODELS.get(usize::from(vehicle_model.checked_sub(400)?)).copied()
}

/// The kind of part `component` is (index into a vehicle's parts), None for an id that is not a part.
pub(crate) fn component_slot(component: u16) -> Option<usize> {
    part(component)?.0.map(usize::from)
}

/// Whether a vehicle of `vehicle_model` takes part `component`: only the automobile family does - the parts of its own
/// list (either side of a pair), and wheels, nitro, hydraulics and the stereo, which every car takes.
pub(crate) fn fits(vehicle_model: u16, component: u16) -> bool {
    let (Some((class, own)), Some((Some(slot), partner))) = (model(vehicle_model), part(component)) else {
        return false;
    };
    if class > MAX_PARTS_CLASS {
        return false;
    }
    if matches!(slot, SLOT_NITRO | SLOT_HYDRAULICS | SLOT_STEREO) || WHEELS.contains(&component) {
        return true;
    }
    own.iter().any(|&c| c == component || Some(c) == partner)
}

/// Whether the game lists parts for `vehicle_model` itself, on top of what every car takes.
pub(crate) fn has_own_parts(vehicle_model: u16) -> bool {
    model(vehicle_model).is_some_and(|(class, own)| class <= MAX_PARTS_CLASS && !own.is_empty())
}

/// Every part a vehicle of `vehicle_model` takes.
pub(crate) fn compatible_components(vehicle_model: u16) -> Vec<u16> {
    (MIN_VEHICLE_COMPONENT..=MAX_VEHICLE_COMPONENT)
        .filter(|&c| fits(vehicle_model, c))
        .collect()
}

/// How many paintjobs vehicle `vehicle_model` has.
pub(crate) fn paintjobs(vehicle_model: u16) -> u8 {
    PAINTJOBS
        .iter()
        .find(|&&(m, _)| m == vehicle_model)
        .map_or(0, |&(_, n)| n)
}

/// The nitro charges part `component` comes with (the game's own counts), 0 for a part that is not nitro.
pub(crate) fn nitro_charges(component: u16) -> u8 {
    match component {
        1008 => 5,
        1009 => 2,
        1010 => 10,
        _ => 0,
    }
}

/// Whether `vehicle_model` is a taxi (it has a taxi light).
pub(crate) fn is_taxi(vehicle_model: u16) -> bool {
    TAXIS.contains(&vehicle_model)
}

/// The frames of a vehicle model part `component` goes on: the tuning point it is mounted on (both points for a part
/// that comes in a left and right pair) or the frame it replaces. Empty for a part that needs none: nitro, hydraulics
/// and the stereo change how the vehicle drives and sounds, the wheels replace frames every model has, and a part that
/// replaces a `misc_*` frame goes on a base whose frames the model must carry.
pub(crate) fn part_frames(component: u16) -> &'static [&'static str] {
    match component_slot(component) {
        Some(0) => &["ug_bonnet"],
        Some(1) => &["ug_bonnet_left", "ug_bonnet_right"],
        Some(2) => &["ug_spoiler"],
        Some(3) => &["ug_wing_left", "ug_wing_right"],
        Some(4) => &["ug_frontbullbar"],
        Some(5) => &["ug_backbullbar"],
        Some(6) => &["ug_lights"],
        Some(7) => &["ug_roof"],
        Some(13) => &["exhaust_ok"],
        Some(14) => &["bump_front"],
        Some(15) => &["bump_rear"],
        _ => &[],
    }
}

/// The tuning a resource vehicle model carries of its own (ADR 0079): how many paintjobs it has and the frames parts
/// go on.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ModelTuning {
    pub paintjobs: u8,
    pub frames: Vec<String>,
}

impl ModelTuning {
    /// Whether a vehicle of this model on base `base` takes part `component`: its base takes it, and the model has the
    /// frames it goes on.
    pub(crate) fn fits(&self, base: u16, component: u16) -> bool {
        fits(base, component)
            && part_frames(component)
                .iter()
                .all(|f| self.frames.iter().any(|own| own == f))
    }

    /// Every part a vehicle of this model on base `base` takes.
    pub(crate) fn compatible_components(&self, base: u16) -> Vec<u16> {
        (MIN_VEHICLE_COMPONENT..=MAX_VEHICLE_COMPONENT)
            .filter(|&c| self.fits(base, c))
            .collect()
    }

    /// The extras of the model: its frames `extra1` .. `extra6`, counted as the game counts them.
    pub(crate) fn extra_count(&self) -> u8 {
        const EXTRAS: [&str; 6] = ["extra1", "extra2", "extra3", "extra4", "extra5", "extra6"];
        EXTRAS.iter().filter(|&&e| self.frames.iter().any(|f| f == e)).count() as u8
    }
}

// Each part's kind and the other part of its pair, indexed by `id - MIN_VEHICLE_COMPONENT`.
#[rustfmt::skip]
const PARTS: [(Option<u8>, Option<u16>); 194] = [
    (Some(2), None), // 1000
    (Some(2), None), // 1001
    (Some(2), None), // 1002
    (Some(2), None), // 1003
    (Some(0), None), // 1004
    (Some(0), None), // 1005
    (Some(7), None), // 1006
    (Some(3), Some(1017)), // 1007
    (Some(8), None), // 1008
    (Some(8), None), // 1009
    (Some(8), None), // 1010
    (Some(0), None), // 1011
    (Some(0), None), // 1012
    (Some(6), None), // 1013
    (Some(2), None), // 1014
    (Some(2), None), // 1015
    (Some(2), None), // 1016
    (Some(3), Some(1007)), // 1017
    (Some(13), None), // 1018
    (Some(13), None), // 1019
    (Some(13), None), // 1020
    (Some(13), None), // 1021
    (Some(13), None), // 1022
    (Some(2), None), // 1023
    (Some(6), None), // 1024
    (Some(12), None), // 1025
    (Some(3), Some(1027)), // 1026
    (Some(3), Some(1026)), // 1027
    (Some(13), None), // 1028
    (Some(13), None), // 1029
    (Some(3), Some(1031)), // 1030
    (Some(3), Some(1030)), // 1031
    (Some(7), None), // 1032
    (Some(7), None), // 1033
    (Some(13), None), // 1034
    (Some(7), None), // 1035
    (Some(3), Some(1040)), // 1036
    (Some(13), None), // 1037
    (Some(7), None), // 1038
    (Some(3), Some(1041)), // 1039
    (Some(3), Some(1036)), // 1040
    (Some(3), Some(1039)), // 1041
    (Some(3), Some(1099)), // 1042
    (Some(13), None), // 1043
    (Some(13), None), // 1044
    (Some(13), None), // 1045
    (Some(13), None), // 1046
    (Some(3), Some(1051)), // 1047
    (Some(3), Some(1052)), // 1048
    (Some(2), None), // 1049
    (Some(2), None), // 1050
    (Some(3), Some(1047)), // 1051
    (Some(3), Some(1048)), // 1052
    (Some(7), None), // 1053
    (Some(7), None), // 1054
    (Some(7), None), // 1055
    (Some(3), Some(1062)), // 1056
    (Some(3), Some(1063)), // 1057
    (Some(2), None), // 1058
    (Some(13), None), // 1059
    (Some(2), None), // 1060
    (Some(7), None), // 1061
    (Some(3), Some(1056)), // 1062
    (Some(3), Some(1057)), // 1063
    (Some(13), None), // 1064
    (Some(13), None), // 1065
    (Some(13), None), // 1066
    (Some(7), None), // 1067
    (Some(7), None), // 1068
    (Some(3), Some(1071)), // 1069
    (Some(3), Some(1072)), // 1070
    (Some(3), Some(1069)), // 1071
    (Some(3), Some(1070)), // 1072
    (Some(12), None), // 1073
    (Some(12), None), // 1074
    (Some(12), None), // 1075
    (Some(12), None), // 1076
    (Some(12), None), // 1077
    (Some(12), None), // 1078
    (Some(12), None), // 1079
    (Some(12), None), // 1080
    (Some(12), None), // 1081
    (Some(12), None), // 1082
    (Some(12), None), // 1083
    (Some(12), None), // 1084
    (Some(12), None), // 1085
    (Some(10), None), // 1086
    (Some(9), None), // 1087
    (Some(7), None), // 1088
    (Some(13), None), // 1089
    (Some(3), Some(1094)), // 1090
    (Some(7), None), // 1091
    (Some(13), None), // 1092
    (Some(3), Some(1095)), // 1093
    (Some(3), Some(1090)), // 1094
    (Some(3), Some(1093)), // 1095
    (Some(12), None), // 1096
    (Some(12), None), // 1097
    (Some(12), None), // 1098
    (Some(3), Some(1042)), // 1099
    (Some(16), None), // 1100
    (Some(3), Some(1122)), // 1101
    (Some(3), Some(1133)), // 1102
    (Some(7), None), // 1103
    (Some(13), None), // 1104
    (Some(13), None), // 1105
    (Some(3), Some(1124)), // 1106
    (Some(3), Some(1108)), // 1107
    (Some(3), Some(1107)), // 1108
    (Some(5), None), // 1109
    (Some(5), None), // 1110
    (Some(0), None), // 1111
    (Some(0), None), // 1112
    (Some(13), None), // 1113
    (Some(13), None), // 1114
    (Some(4), None), // 1115
    (Some(4), None), // 1116
    (Some(14), None), // 1117
    (Some(3), Some(1120)), // 1118
    (Some(3), Some(1121)), // 1119
    (Some(3), Some(1118)), // 1120
    (Some(3), Some(1119)), // 1121
    (Some(3), Some(1101)), // 1122
    (Some(16), None), // 1123
    (Some(3), Some(1106)), // 1124
    (Some(16), None), // 1125
    (Some(13), None), // 1126
    (Some(13), None), // 1127
    (Some(7), None), // 1128
    (Some(13), None), // 1129
    (Some(7), None), // 1130
    (Some(7), None), // 1131
    (Some(13), None), // 1132
    (Some(3), Some(1102)), // 1133
    (Some(3), Some(1137)), // 1134
    (Some(13), None), // 1135
    (Some(13), None), // 1136
    (Some(3), Some(1134)), // 1137
    (Some(2), None), // 1138
    (Some(2), None), // 1139
    (Some(15), None), // 1140
    (Some(15), None), // 1141
    (Some(1), Some(1143)), // 1142
    (Some(1), Some(1142)), // 1143
    (Some(1), Some(1145)), // 1144
    (Some(1), Some(1144)), // 1145
    (Some(2), None), // 1146
    (Some(2), None), // 1147
    (Some(15), None), // 1148
    (Some(15), None), // 1149
    (Some(15), None), // 1150
    (Some(15), None), // 1151
    (Some(14), None), // 1152
    (Some(14), None), // 1153
    (Some(15), None), // 1154
    (Some(14), None), // 1155
    (Some(15), None), // 1156
    (Some(14), None), // 1157
    (Some(2), None), // 1158
    (Some(15), None), // 1159
    (Some(14), None), // 1160
    (Some(15), None), // 1161
    (Some(2), None), // 1162
    (Some(2), None), // 1163
    (Some(2), None), // 1164
    (Some(14), None), // 1165
    (Some(14), None), // 1166
    (Some(15), None), // 1167
    (Some(15), None), // 1168
    (Some(14), None), // 1169
    (Some(14), None), // 1170
    (Some(14), None), // 1171
    (Some(14), None), // 1172
    (Some(14), None), // 1173
    (Some(14), None), // 1174
    (Some(14), None), // 1175
    (Some(15), None), // 1176
    (Some(15), None), // 1177
    (Some(15), None), // 1178
    (Some(14), None), // 1179
    (Some(15), None), // 1180
    (Some(14), None), // 1181
    (Some(14), None), // 1182
    (Some(15), None), // 1183
    (Some(15), None), // 1184
    (Some(14), None), // 1185
    (Some(15), None), // 1186
    (Some(15), None), // 1187
    (Some(14), None), // 1188
    (Some(14), None), // 1189
    (Some(14), None), // 1190
    (Some(14), None), // 1191
    (Some(15), None), // 1192
    (Some(15), None), // 1193
];

// Every wheel part (the carmods wheel groups).
const WHEELS: [u16; 17] = [
    1025, 1073, 1074, 1075, 1076, 1077, 1078, 1079, 1080, 1081, 1082, 1083, 1084, 1085, 1096, 1097, 1098,
];

// Each vehicle model's class and own part list, indexed by `model - 400`.
#[rustfmt::skip]
const MODELS: [(u8, &[u16]); 212] = [
    (0, &[1020, 1021, 1019, 1018, 1013, 1024, 1008, 1009, 1010, 1087, 1086]), // 400
    (0, &[1005, 1004, 1143, 1145, 1020, 1019, 1013, 1008, 1009, 1010, 1006, 1001, 1003, 1007, 1087, 1086]), // 401
    (0, &[1009, 1009, 1010, 1087, 1086]), // 402
    (0, &[]), // 403
    (0, &[1020, 1021, 1019, 1013, 1008, 1009, 1010, 1002, 1016, 1000, 1007, 1087, 1086]), // 404
    (0, &[1020, 1021, 1019, 1018, 1008, 1009, 1010, 1001, 1014, 1023, 1000, 1087, 1086]), // 405
    (1, &[]), // 406
    (0, &[]), // 407
    (0, &[]), // 408
    (0, &[1009, 1087, 1086]), // 409
    (0, &[1019, 1021, 1020, 1013, 1024, 1008, 1009, 1010, 1001, 1023, 1003, 1007, 1087, 1086]), // 410
    (0, &[1009, 1008, 1010, 1087, 1086]), // 411
    (0, &[1008, 1009, 1010, 1087, 1086]), // 412
    (0, &[]), // 413
    (0, &[]), // 414
    (0, &[1019, 1018, 1008, 1009, 1010, 1001, 1023, 1003, 1007, 1087, 1086]), // 415
    (0, &[]), // 416
    (3, &[]), // 417
    (0, &[1020, 1021, 1008, 1009, 1010, 1006, 1002, 1016, 1087, 1086]), // 418
    (0, &[1008, 1009, 1010, 1087, 1086]), // 419
    (0, &[1005, 1004, 1021, 1019, 1008, 1009, 1010, 1001, 1003, 1087, 1086]), // 420
    (0, &[1020, 1021, 1019, 1018, 1008, 1009, 1010, 1014, 1023, 1016, 1000, 1087, 1086]), // 421
    (0, &[1020, 1021, 1019, 1013, 1008, 1009, 1010, 1007, 1087, 1086]), // 422
    (0, &[]), // 423
    (0, &[]), // 424
    (3, &[]), // 425
    (0, &[1005, 1004, 1021, 1019, 1008, 1009, 1010, 1006, 1001, 1003, 1087, 1086]), // 426
    (0, &[]), // 427
    (0, &[]), // 428
    (0, &[1008, 1009, 1010, 1087, 1086]), // 429
    (5, &[]), // 430
    (0, &[]), // 431
    (0, &[]), // 432
    (0, &[]), // 433
    (0, &[]), // 434
    (11, &[]), // 435
    (0, &[1020, 1021, 1022, 1019, 1013, 1008, 1009, 1010, 1006, 1001, 1003, 1007, 1087, 1086]), // 436
    (0, &[]), // 437
    (0, &[1008, 1009, 1010, 1087, 1086]), // 438
    (0, &[1003, 1023, 1001, 1008, 1009, 1010, 1007, 1143, 1145, 1013, 1087, 1086]), // 439
    (0, &[]), // 440
    (0, &[]), // 441
    (0, &[1008, 1009, 1010, 1087, 1086]), // 442
    (0, &[]), // 443
    (1, &[]), // 444
    (0, &[1008, 1009, 1010, 1087, 1086]), // 445
    (5, &[]), // 446
    (3, &[]), // 447
    (9, &[]), // 448
    (6, &[]), // 449
    (11, &[]), // 450
    (0, &[1008, 1009, 1010, 1087, 1086]), // 451
    (5, &[]), // 452
    (5, &[]), // 453
    (5, &[]), // 454
    (0, &[]), // 455
    (0, &[]), // 456
    (0, &[]), // 457
    (0, &[1008, 1009, 1010, 1087, 1086]), // 458
    (0, &[]), // 459
    (4, &[]), // 460
    (9, &[]), // 461
    (9, &[]), // 462
    (9, &[]), // 463
    (4, &[]), // 464
    (3, &[]), // 465
    (0, &[1008, 1009, 1010, 1087, 1086]), // 466
    (0, &[1008, 1009, 1010, 1087, 1086]), // 467
    (9, &[]), // 468
    (3, &[]), // 469
    (0, &[]), // 470
    (2, &[]), // 471
    (5, &[]), // 472
    (5, &[]), // 473
    (0, &[1008, 1009, 1010, 1087, 1086]), // 474
    (0, &[1008, 1009, 1010, 1087, 1086]), // 475
    (4, &[]), // 476
    (0, &[1020, 1021, 1019, 1018, 1008, 1009, 1010, 1006, 1007, 1087, 1086]), // 477
    (0, &[1005, 1004, 1012, 1020, 1021, 1022, 1013, 1024, 1008, 1009, 1010, 1087, 1086]), // 478
    (0, &[1008, 1009, 1010, 1087, 1086]), // 479
    (0, &[1008, 1009, 1010, 1087, 1086]), // 480
    (10, &[]), // 481
    (0, &[]), // 482
    (0, &[]), // 483
    (5, &[]), // 484
    (0, &[]), // 485
    (0, &[]), // 486
    (3, &[]), // 487
    (3, &[]), // 488
    (0, &[1005, 1004, 1020, 1019, 1018, 1013, 1024, 1008, 1009, 1010, 1006, 1002, 1016, 1000, 1087, 1086]), // 489
    (0, &[]), // 490
    (0, &[1143, 1145, 1020, 1021, 1019, 1018, 1008, 1009, 1010, 1014, 1023, 1003, 1007, 1087, 1086]), // 491
    (0, &[1005, 1004, 1008, 1009, 1010, 1006, 1016, 1000, 1087, 1086]), // 492
    (5, &[]), // 493
    (0, &[]), // 494
    (0, &[]), // 495
    (0, &[1006, 1007, 1011, 1019, 1023, 1001, 1008, 1009, 1010, 1003, 1002, 1143, 1020, 1087, 1086]), // 496
    (3, &[]), // 497
    (0, &[]), // 498
    (0, &[]), // 499
    (0, &[1020, 1021, 1019, 1013, 1024, 1008, 1009, 1010, 1087, 1086]), // 500
    (3, &[]), // 501
    (0, &[]), // 502
    (0, &[]), // 503
    (0, &[]), // 504
    (0, &[]), // 505
    (0, &[1009, 1087, 1086]), // 506
    (0, &[1008, 1009, 1010, 1087, 1086]), // 507
    (0, &[]), // 508
    (10, &[]), // 509
    (10, &[]), // 510
    (4, &[]), // 511
    (4, &[]), // 512
    (4, &[]), // 513
    (0, &[]), // 514
    (0, &[]), // 515
    (0, &[1004, 1020, 1021, 1019, 1018, 1008, 1009, 1010, 1002, 1015, 1016, 1000, 1007, 1087, 1086]), // 516
    (0, &[1143, 1145, 1020, 1019, 1018, 1008, 1009, 1010, 1002, 1023, 1016, 1003, 1007, 1087, 1086]), // 517
    (0, &[1005, 1143, 1145, 1020, 1018, 1013, 1008, 1009, 1010, 1006, 1001, 1023, 1003, 1007, 1087, 1086]), // 518
    (4, &[]), // 519
    (4, &[]), // 520
    (9, &[]), // 521
    (9, &[]), // 522
    (9, &[]), // 523
    (0, &[]), // 524
    (0, &[]), // 525
    (0, &[1008, 1009, 1010, 1087, 1086]), // 526
    (0, &[1021, 1020, 1018, 1008, 1009, 1010, 1001, 1014, 1015, 1007, 1087, 1086]), // 527
    (0, &[]), // 528
    (0, &[1012, 1011, 1020, 1019, 1018, 1008, 1009, 1010, 1006, 1001, 1023, 1003, 1007, 1087, 1086]), // 529
    (0, &[]), // 530
    (0, &[]), // 531
    (0, &[]), // 532
    (0, &[1008, 1009, 1010, 1087, 1086]), // 533
    (0, &[1126, 1127, 1179, 1185, 1100, 1123, 1125, 1008, 1009, 1010, 1180, 1178, 1122, 1106, 1087, 1086]), // 534
    (0, &[1109, 1110, 1113, 1114, 1115, 1116, 1117, 1008, 1009, 1010, 1118, 1119, 1087, 1086]), // 535
    (0, &[1104, 1105, 1182, 1181, 1008, 1009, 1010, 1184, 1183, 1128, 1103, 1108, 1087, 1086]), // 536
    (6, &[]), // 537
    (6, &[]), // 538
    (4, &[]), // 539
    (0, &[1004, 1143, 1145, 1020, 1019, 1018, 1024, 1008, 1009, 1010, 1006, 1001, 1023, 1007, 1087, 1086]), // 540
    (0, &[1008, 1009, 1010, 1087, 1086]), // 541
    (0, &[1145, 1020, 1021, 1019, 1018, 1008, 1009, 1010, 1014, 1015, 1087, 1086]), // 542
    (0, &[]), // 543
    (0, &[]), // 544
    (0, &[1008, 1009, 1010, 1087, 1086]), // 545
    (0, &[1004, 1143, 1145, 1019, 1018, 1024, 1008, 1009, 1010, 1006, 1002, 1001, 1023, 1007, 1087, 1086]), // 546
    (0, &[1143, 1020, 1021, 1019, 1018, 1008, 1009, 1010, 1016, 1003, 1000, 1087, 1086]), // 547
    (3, &[]), // 548
    (0, &[1012, 1011, 1143, 1145, 1020, 1019, 1018, 1008, 1009, 1010, 1001, 1023, 1003, 1007, 1087, 1086]), // 549
    (0, &[1005, 1004, 1143, 1145, 1020, 1019, 1018, 1008, 1009, 1010, 1006, 1001, 1023, 1003, 1087, 1086]), // 550
    (0, &[1005, 1020, 1021, 1019, 1018, 1008, 1009, 1010, 1006, 1002, 1023, 1016, 1003, 1087, 1086]), // 551
    (0, &[]), // 552
    (4, &[]), // 553
    (0, &[]), // 554
    (0, &[1008, 1009, 1010, 1087, 1086]), // 555
    (1, &[]), // 556
    (1, &[]), // 557
    (0, &[1092, 1089, 1166, 1165, 1008, 1009, 1010, 1168, 1167, 1088, 1091, 1164, 1163, 1090, 1093, 1087, 1086]), // 558
    (0, &[1065, 1066, 1160, 1173, 1008, 1009, 1010, 1159, 1161, 1162, 1158, 1067, 1068, 1069, 1070, 1009, 1087, 1086]), // 559
    (0, &[1028, 1029, 1169, 1170, 1008, 1009, 1010, 1141, 1140, 1032, 1033, 1138, 1139, 1026, 1031, 1087, 1086]), // 560
    (0, &[1064, 1059, 1155, 1157, 1008, 1009, 1010, 1154, 1156, 1055, 1061, 1058, 1060, 1056, 1057, 1087, 1086]), // 561
    (0, &[1034, 1037, 1171, 1172, 1008, 1009, 1010, 1149, 1148, 1038, 1035, 1147, 1146, 1036, 1039, 1087, 1086]), // 562
    (3, &[]), // 563
    (0, &[]), // 564
    (0, &[1046, 1045, 1153, 1152, 1008, 1009, 1010, 1150, 1151, 1054, 1053, 1049, 1050, 1047, 1048, 1087, 1086]), // 565
    (0, &[1008, 1009, 1010, 1087, 1086]), // 566
    (0, &[1129, 1132, 1189, 1188, 1008, 1009, 1010, 1187, 1186, 1130, 1131, 1133, 1087, 1086]), // 567
    (0, &[]), // 568
    (6, &[]), // 569
    (6, &[]), // 570
    (0, &[]), // 571
    (0, &[]), // 572
    (1, &[]), // 573
    (0, &[]), // 574
    (0, &[1044, 1043, 1174, 1175, 1008, 1009, 1010, 1176, 1177, 1042, 1087, 1086]), // 575
    (0, &[1136, 1135, 1191, 1190, 1008, 1009, 1010, 1192, 1193, 1134, 1087, 1086]), // 576
    (4, &[]), // 577
    (0, &[]), // 578
    (0, &[1008, 1009, 1010, 1087, 1086]), // 579
    (0, &[1020, 1018, 1008, 1009, 1010, 1006, 1001, 1023, 1007, 1087, 1086]), // 580
    (9, &[]), // 581
    (0, &[]), // 582
    (0, &[]), // 583
    (11, &[]), // 584
    (0, &[1143, 1145, 1020, 1019, 1018, 1013, 1008, 1009, 1010, 1006, 1001, 1023, 1003, 1007, 1087, 1086]), // 585
    (9, &[]), // 586
    (0, &[1008, 1009, 1010, 1087, 1086]), // 587
    (0, &[]), // 588
    (0, &[1005, 1004, 1145, 1020, 1018, 1008, 1009, 1010, 1024, 1013, 1006, 1016, 1000, 1007, 1087, 1086]), // 589
    (6, &[]), // 590
    (11, &[]), // 591
    (4, &[]), // 592
    (4, &[]), // 593
    (0, &[]), // 594
    (5, &[]), // 595
    (0, &[]), // 596
    (0, &[]), // 597
    (0, &[]), // 598
    (0, &[]), // 599
    (0, &[1005, 1004, 1020, 1022, 1018, 1013, 1008, 1009, 1010, 1006, 1007, 1087, 1086]), // 600
    (0, &[]), // 601
    (0, &[1008, 1009, 1010, 1087, 1086]), // 602
    (0, &[1145, 1143, 1020, 1019, 1018, 1024, 1008, 1009, 1010, 1006, 1001, 1023, 1007, 1087, 1086]), // 603
    (0, &[]), // 604
    (0, &[]), // 605
    (11, &[]), // 606
    (11, &[]), // 607
    (11, &[]), // 608
    (0, &[]), // 609
    (11, &[]), // 610
    (11, &[]), // 611
];

// The paintjob count of every model that has any (the game's count less its last, plain-colors entry).
const PAINTJOBS: [(u16, u8); 13] = [
    (483, 1),
    (534, 3),
    (535, 3),
    (536, 3),
    (558, 3),
    (559, 3),
    (560, 3),
    (561, 3),
    (562, 3),
    (565, 3),
    (567, 3),
    (575, 2),
    (576, 3),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_fits_only_a_car_that_takes_it() {
        // The Landstalker's own list has the 1020 exhaust, not the 1000 spoiler.
        assert!(fits(400, 1020));
        assert!(!fits(400, 1000));
        // Nitro, hydraulics, the stereo and every wheel go on every car.
        for c in [1008, 1009, 1010, 1087, 1086, 1025, 1080, 1098] {
            assert!(fits(400, c), "part {c}");
        }
        // A boat, a motorbike and the Vortex take nothing.
        for model in [430, 522, 539] {
            assert!(compatible_components(model).is_empty(), "model {model}");
        }
        // Not a part, not a vehicle.
        assert!(!fits(400, 999) && !fits(400, 1194) && !fits(399, 1010) && !fits(612, 1010));
    }

    #[test]
    fn either_side_of_a_pair_fits_where_its_partner_is_listed() {
        // The 401 lists the 1007 side skirt; its pair is 1017.
        assert_eq!(part(1007), Some((Some(3), Some(1017))));
        assert!(fits(401, 1007) && fits(401, 1017));
    }

    #[test]
    fn kinds_and_paintjobs_are_the_games() {
        assert_eq!(component_slot(1010), Some(8));
        assert_eq!(component_slot(1087), Some(9));
        assert_eq!(component_slot(1080), Some(12));
        assert_eq!(component_slot(1000), Some(2));
        assert_eq!(component_slot(999), None);
        assert_eq!(
            (paintjobs(534), paintjobs(483), paintjobs(575), paintjobs(400)),
            (3, 1, 2, 0)
        );
        assert!(is_taxi(420) && is_taxi(438) && !is_taxi(400));
    }

    #[test]
    fn a_resource_model_takes_a_part_of_its_base_where_it_has_its_frames() {
        let bare = ModelTuning::default();
        let points = ModelTuning {
            paintjobs: 0,
            frames: ["chassis", "ug_spoiler", "ug_wing_left", "bump_front"]
                .map(String::from)
                .to_vec(),
        };
        // The Elegy's 1146 spoiler goes on `ug_spoiler`.
        assert!(points.fits(562, 1146) && !bare.fits(562, 1146));
        // A part its base does not take never fits.
        assert!(!points.fits(400, 1146));
        // Side skirts come in pairs: both points.
        assert_eq!(part_frames(1036), ["ug_wing_left", "ug_wing_right"]);
        assert!(!points.fits(562, 1036));
        // Nitro and wheels need no frame of their own.
        assert!(bare.fits(562, 1010) && bare.fits(562, 1073));
        // The Elegy's 1171 front bumper replaces `bump_front`.
        assert!(points.fits(562, 1171) && !bare.fits(562, 1171));
        assert!(points.compatible_components(562).contains(&1146));
        assert!(!bare.compatible_components(562).contains(&1146));
    }
}
