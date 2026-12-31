//! Wire protocol codec, the canonical packet layout. Pure (no I/O, no tokio): `Inbound` is decoded from clients,
//! `Outbound` encoded to them. Little-endian. Field semantics, units, ranges and authority: docs/protocol/README.md.
//!
//! Envelope (ADR 0004):
//! - `PROTOCOL_VERSION` is checked at handshake only; a mismatch gets no ServerHello (fail-closed);
//! - packets travel on the game connection (ADR 0066), which authenticates them, so no packet carries a session secret;
//! - state packets carry a monotonic `seq` against stale/out-of-order delivery;
//! - S->C subject packets carry the subject's `player_token` (its generation), so a reused `player_id` is not
//!   resurrected by a delayed packet;
//! - reliable-lane packets carry `event_id`, the position in that direction's per-connection stream (ADR 0007).
//!
//! Decoding is strict: a wrong length or a non-finite `Frame` float decodes to `None`. `decode` never panics. It reads
//! each payload in wire order through `Reader`, whose `finish` rejects bytes left over, so a packet's length is what its
//! decode reads.
//!
//! A field's range, the id classes it may carry and its value on a fresh connection are part of the wire contract and live
//! here with the packet; policy only the server knows (anti-cheat bounds, pace, damage tables) lives in the domain modules.
//!
//! One file per page of the specification (`connection`, `player`, `combat`, `vehicles`, `world`, `ui`, `resources`,
//! `editor`) holds its packets' ids, field ranges and validators and their arms of the codec (`decode_<page>` /
//! `encode_<page>`); this file keeps the packet enums, `Reader` and `Writer`, what several pages share and the dispatch
//! that asks each page in turn. A packet's length is what its decode reads and its encode writes. Every public item is
//! re-exported here, so callers use `protocol::Name`.

/// Wire protocol revision, bumped on any layout change and checked only at handshake: a strict match, unrelated to the
/// component versions. Older revisions are not supported. The current layout is docs/protocol/README.md.
pub const PROTOCOL_VERSION: u16 = 271;

mod combat;
mod connection;
mod editor;
mod fixed;
mod player;
mod resources;
mod ui;
mod vehicles;
mod voice;
mod world;

pub use fixed::{
    BRAKE_SCALE, INPUT_SCALE, PEDAL_SCALE, POSITION_SCALE, RADIAN_SCALE, ROPE_SCALE, ROTOR_SCALE, TURN_DEGREES,
    TURN_RADIANS, UNIT_SCALE, VELOCITY_SCALE, VITAL_SCALE, WIDE_SCALE,
};
pub(crate) use player::camera_point_ok;
pub use player::{MAX_CAMERA_COORD, MAX_CAMERA_TRANSITION_MS, MIN_CAMERA_LOOK_DISTANCE};
pub(crate) use ui::{
    KEY_BACKSPACE, KEY_CAPSLOCK, KEY_DOWN, KEY_ENTER, KEY_F1, KEY_F2, KEY_F5, KEY_F7, KEY_F8, KEY_F11, KEY_F12,
    KEY_LEFT, KEY_LEFT_ALT, KEY_LEFT_CTRL, KEY_LEFT_SHIFT, KEY_MOUSE_LEFT, KEY_MOUSE_MIDDLE, KEY_MOUSE_RIGHT,
    KEY_SPACE, KEY_TAB, MOD_ALT, MOD_CTRL, MOD_SHIFT, NAMED_KEYS,
};
pub use ui::{key_is_bindable, mods_fit_key};
pub use voice::{MAX_VOICE_CHANNELS, MAX_VOICE_OCCLUSION, VoiceChannel};
pub(crate) use world::{
    WORLD_HALF_EXTENT, WORLD_MAX_Z, WORLD_MIN_Z, gang_zone_area_ok, pickup_pos_in_world, pos_in_world,
};

pub use combat::{
    DAMAGE_ATTACKER_ACTOR, DAMAGE_ATTACKER_PLAYER, DAMAGE_ATTACKER_WORLD_WEAPON, DAMAGE_MULTIPLIER_COUNT,
    DAMAGE_MULTIPLIER_WEAPONS, DEFAULT_DEATH_POSE, DRIVEBY_FIRST_WEAPON, DRIVEBY_ON_FOOT, DamageReportBody,
    GAME_DAMAGE_MULTIPLIER, GLITCH_FAST_FIRE, GLITCH_QUICK_RELOAD, GLITCHES, KEY_AIM, KEY_FIRE, MAX_DAMAGE_MULTIPLIER,
    MAX_DRIVEBY_INTERVAL_MS, MAX_EXPLOSION_TYPE, MAX_EXTINGUISH_RADIUS, MAX_FIRE_SIZE, MAX_MONEY, MAX_PROJECTILE_SPEED,
    MAX_VITAL_REWARD, MAX_VITAL_SET, MAX_WEAPON_AMMO, MAX_WEAPON_SKILL, MAX_WEAPON_TYPE, MIN_DRIVEBY_INTERVAL_MS,
    MIN_FIRE_SIZE, MIN_MONEY, MODEL_HUNTER, MODEL_HYDRA, NO_PLAYER, ShotHit, WEAPON_DROWNING, WEAPON_EXPLOSION,
    WEAPON_EXTINGUISHER, WEAPON_FALL, WEAPON_FLAMETHROWER, WEAPON_FLARE, WEAPON_FREEFALL_BOMB, WEAPON_MOVE_SPEED_MAX,
    WEAPON_PROPERTIES, WEAPON_PROPERTY_CLIP, WEAPON_PROPERTY_DAMAGE, WEAPON_PROPERTY_ENTRIES,
    WEAPON_PROPERTY_FIRST_FLAG, WEAPON_PROPERTY_HEAVY, WEAPON_PROPERTY_LOOPS, WEAPON_PROPERTY_RANGE,
    WEAPON_PROPERTY_RANGES, WEAPON_RAMMED_BY_VEHICLE, WEAPON_ROCKET, WEAPON_ROCKET_HS, WEAPON_RUN_OVER_BY_VEHICLE,
    WEAPON_SKILL_COUNT, WEAPON_SKILL_POOR, WEAPON_SKILL_PRO, WEAPON_SKILL_STD, WEAPON_SPRAYCAN,
    damage_multiplier_index, damage_multiplier_ok, extinguish_radius_ok, fire_size_ok, is_area_damage_weapon,
    is_continuous_damage_weapon, is_death_pose, is_environment_damage_weapon, is_hitscan_weapon, is_melee_weapon,
    is_projectile_weapon, is_server_projectile_weapon, is_valid_weapon_type, is_vehicle_damage_weapon,
    is_vehicle_ordnance, projectile_forward_ok, projectile_velocity_ok, weapon_has_properties, weapon_property_tier_ok,
    weapon_property_value_ok,
};
pub use connection::{
    AUTH_ASSERTION_LEN, BINDING_LEN, CONNECT_REJECT_TEXT_LEN, CREDENTIAL_CONTEXT, CREDENTIAL_KEY_LEN, ConnectRefusal,
    DISCORD_LEN, HelloCredential, KEEPALIVE_NO_RTT, LANGUAGE_LEN, MAP_TEXT_LEN, MAX_NAME_CHARS, MAX_PASSWORD_BYTES,
    MIN_NAME_CHARS, MODE_TEXT_LEN, NONCE_LEN, PASSWORD_KEY_ROUNDS, PASSWORD_PROOF_CONTEXT, PASSWORD_PROOF_LEN,
    QUERY_FIELDS_REQUEST_LEN, QUERY_MAGIC, QUERY_MAX_ROTATIONS, QUERY_PACKET_ID, QUERY_REQUEST_LEN,
    QUERY_SIGNATURE_CONTEXT, QUERY_VERSION, QueryAnswer, QueryFields, REDIRECT_HOST_LEN, RELIABLE_BUNDLE_MAX_LEN,
    SERVER_KEY_LEN, SIGNATURE_LEN, UnsignedQueryAnswer, WEBSITE_LEN, auth_assertion_str_ok, credential_message,
    password_key, password_proof, password_proof_ok, read_query_request, redirect_host_ok, redirect_offer_ok,
};
pub use editor::{
    EDIT_COMMIT, EDIT_DESELECT, EDIT_KIND_COLSHAPE, EDIT_KIND_GANG_ZONE, EDIT_KIND_OBJECT, EDIT_KIND_PICKUP,
    EDIT_KIND_VEHICLE, EDIT_PICK, EDIT_SELECT, EditPoints, MAX_STUDIO_ATTRS, MAX_STUDIO_GROUP, MAX_STUDIO_GROUPS,
    MAX_STUDIO_ITEMS, MAX_STUDIO_OPTIONS, MAX_STUDIO_ROW_DEPTH, MAX_STUDIO_ROWS, MAX_STUDIO_SEARCH_MODELS,
    STUDIO_ACTION_KEY_LEN, STUDIO_ACTIONS, STUDIO_ANSWER_KEY_LEN, STUDIO_ANSWER_TEXT_LEN, STUDIO_ATTACH_BEGIN,
    STUDIO_ATTR_KEY_LEN, STUDIO_ATTR_VALUE_LEN, STUDIO_BLOCK, STUDIO_BLOCK_DOWN, STUDIO_BLOCK_OPS, STUDIO_BLOCK_REMOVE,
    STUDIO_BLOCK_UP, STUDIO_CATALOG_GAME, STUDIO_CATALOG_MODEL, STUDIO_CATALOG_NONE, STUDIO_CATALOG_PICKUP,
    STUDIO_CATALOG_VEHICLE, STUDIO_DELETE, STUDIO_DETACH, STUDIO_DUPLICATE, STUDIO_FORM_ATTACH, STUDIO_FORM_ATTRS,
    STUDIO_FORM_DELETE, STUDIO_FORM_DETACH, STUDIO_FORM_DUPLICATE, STUDIO_FORM_REPLACE, STUDIO_FORM_TITLE_LEN,
    STUDIO_HINT_LEN, STUDIO_ID_LEN, STUDIO_KEY_LEN, STUDIO_KINDS, STUDIO_LABEL_LEN, STUDIO_LINK_FROM,
    STUDIO_LINK_ON_DEMAND, STUDIO_NOTE_LEN, STUDIO_OPEN, STUDIO_PICK, STUDIO_PICK_BEGIN, STUDIO_PICK_CANCEL,
    STUDIO_PICKING, STUDIO_PLACE, STUDIO_PLACE_AREA, STUDIO_PLAY_SPAWN, STUDIO_REF_GO, STUDIO_REF_LOGIC,
    STUDIO_RELOAD_MODELS, STUDIO_REMOVE_ATTR, STUDIO_REPLACE, STUDIO_ROW_NAME_LEN, STUDIO_ROWS, STUDIO_SEARCH,
    STUDIO_SEARCH_LEN, STUDIO_SELECT, STUDIO_SELECT_GROUP, STUDIO_SET_ATTR, STUDIO_SET_FIELD, STUDIO_SETTING,
    STUDIO_SOURCE_BUILDING, STUDIO_SOURCE_EFFECT, STUDIO_SOURCE_GAME, STUDIO_SOURCE_LOGIC, STUDIO_SOURCE_MODEL,
    STUDIO_SOURCE_PICKUP, STUDIO_SOURCE_VEHICLE, STUDIO_TEXT_LEN, STUDIO_TITLE_LEN, STUDIO_UNSAVED, StudioEntities,
    StudioFieldValue, StudioFormHead, StudioFormPart, StudioGroup, StudioItem, StudioModels, StudioRow, StudioRowsHead,
    StudioRowsPart, StudioState, StudioText, StudioValue, edit_camera_ok, edit_kind_ok, edit_snap_ok,
    studio_attr_key_ok, studio_catalog_source, studio_id_ok, studio_items_ok, studio_key_ok, studio_text_ok,
};
pub use player::{
    ANIM_FLAG_DONT_INTERRUPT, ANIM_FLAG_FREEZE, ANIM_FLAG_LOCK_X, ANIM_FLAG_LOCK_Y, ANIM_FLAG_LOOP,
    ANIM_FLAG_RETAIN_STATE, AUDIO_SOURCE_FILE, AUDIO_SOURCE_URL, AUDIO_STREAM_URL_LEN, AudioSource, CAMERA_FIXED,
    CAMERA_FREE, CAMERA_OWN, CAMERA_SPECTATE, CAMERA_SPECTATE_VEHICLE, DEFAULT_AUDIO_STREAM_DISTANCE,
    DEFAULT_FIGHTING_STYLE, DEFAULT_GRAVITY, FRAME_KEYS, Frame, JET_ANGLE_MAX, JET_STRAFE_MAX, MAX_ANIM_SPEED,
    MAX_AREA, MAX_AUDIO_STREAM_DISTANCE, MAX_AUDIO_STREAM_URL_LEN, MAX_GRAVITY, MAX_PARACHUTE_STAGE, MAX_PLAYER_STAT,
    MAX_SET_VELOCITY, MAX_SOUND_OFFSET, MAX_SPECIAL_ACTION, MAX_WANTED_LEVEL, MAX_WEAPON_STATE, MAX_WORLD_BOUND,
    NO_AIM_TARGET, PlayerTraits, REPLAYED_KEYS, SOUNDS, SPECIAL_ACTION_BEER, SPECIAL_ACTION_CARRY,
    SPECIAL_ACTION_CUFFED, SPECIAL_ACTION_DANCE1, SPECIAL_ACTION_DANCE2, SPECIAL_ACTION_DANCE3, SPECIAL_ACTION_DANCE4,
    SPECIAL_ACTION_HANDS_UP, SPECIAL_ACTION_JETPACK, SPECIAL_ACTION_NONE, SPECIAL_ACTION_PHONE, SPECIAL_ACTION_SMOKE,
    SPECIAL_ACTION_SPRUNK, SPECIAL_ACTION_URINATE, SPECIAL_ACTION_WINE, WORLD_SOUNDS, audio_stream_distance_ok,
    audio_stream_url_ok, audio_stream_url_str_ok, audio_stream_volume_ok, gravity_ok, gravity_vector_ok,
    is_fighting_style, padded_text, set_velocity_ok, sound_ok, sound_state_ok, special_action_holds_item,
    world_bounds_ok, world_sound_ok,
};
pub use player::{CLOTHING_SLOTS, FIRST_RESOURCE_ITEM, MAX_RESOURCE_ITEMS, outfit_ok, resource_item_number_ok};
pub use player::{
    CONTROL_AIM, CONTROL_CROUCH, CONTROL_ENTER_EXIT, CONTROL_FIRE, CONTROL_JUMP, CONTROL_SPRINT, CONTROL_VEHICLE_FIRE,
    CONTROL_WEAPON_SWITCH, CONTROLS_ALL, control_keys, controls_ok,
};
pub use player::{Carrier, CarrierKind, MAX_CARRIAGE, MAX_CARRIER_OFFSET};
pub use player::{DAMAGE_PROOF_ALL, DAMAGE_PROOF_ENVIRONMENT, DAMAGE_PROOF_PLAYERS, damage_proof_ok};
#[cfg(test)]
use player::{FrameKeys, PKT_REMOTE_PLAYER_SYNC};
pub use player::{GHOST_EVERYONE, GHOST_NONE};

/// Whether `image` is a number a resource image of entity textures takes (ADR 0087): any but 0.
pub fn resource_image_number_ok(image: u16) -> bool {
    image != 0
}
pub(crate) use resources::put_view_field;
pub use resources::{
    CLIENT_FILE_ENTRY_LEN, CLIENT_FILE_HASH_LEN, CLIENT_PATH_LEN, MAX_CLIENT_FILE_SIZE, MAX_CLIENT_FILES,
    MAX_CLIENT_RESOURCE_SIZE, MAX_PED_BASE, MAX_RESOURCE_IMAGES, MAX_RESOURCE_MODELS, MAX_RESOURCE_TEXTURES,
    MAX_RUNNING_CLIENT_FILES, MAX_RUNNING_CLIENT_RESOURCES, MAX_RUNNING_CLIENT_SIZE, MAX_RUNNING_RESOURCE_IMAGES,
    MAX_RUNNING_RESOURCE_TEXTURES, MAX_VIEW_DATA_PARTS, MAX_VIEW_FIELD_NAME_LEN, MAX_VIEW_FIELDS, MAX_VIEW_ORIGINS,
    MAX_VIEW_TEXT_LEN, MAX_WEB_ORIGIN_LEN, RESOURCE_CLOTHES_BODY_LEN, RESOURCE_CLOTHES_PER_PACKET,
    RESOURCE_CLOTHING_ENTRY_LEN, RESOURCE_IMAGE_ENTRY_LEN, RESOURCE_IMAGES_BODY_LEN, RESOURCE_IMAGES_PER_PACKET,
    RESOURCE_LOOKS_BITS_LEN, RESOURCE_MODEL_ENTRY_LEN, RESOURCE_MODEL_NUMBERS, RESOURCE_MODELS_BODY_LEN,
    RESOURCE_MODELS_PER_PACKET, RESOURCE_NAME_LEN, RESOURCE_TEXTURES_BODY_LEN, TEXTURE_NAME_LEN, VIEW_DATA_LEN,
    VIEW_FIELD_BOOLEAN, VIEW_FIELD_NUMBER, VIEW_FIELD_STRING, VIEW_FIELDS_LEN, VIEW_FLAG_HUD, VIEW_FLAG_VIEW_LAYER,
    VIEW_INPUT_FULL, VIEW_INPUT_NONE, VIEW_INPUT_REGIONS, VIEW_NAME_LEN, VIEW_ORIGINS_LEN, VIEW_STATUS_DOWNLOAD,
    VIEW_STATUS_INTEGRITY, VIEW_STATUS_PAGE, VIEW_STATUS_READY, VIEW_STATUS_UNAVAILABLE, ViewFieldValue,
    client_file_mime, client_path_ok, client_path_str_ok, material_name_str_ok, put_client_file_entry,
    put_resource_clothing_entry, put_resource_image_entry, put_resource_model_entry, put_resource_texture_entry,
    read_client_manifest, read_view_fields, resource_model_number_ok, resource_name_ok, resource_name_str_ok,
    resource_texture_entries, resource_texture_entry_len, texture_name_str_ok, texture_pattern_str_ok, view_name_ok,
    view_name_str_ok, view_origins, web_origin_str_ok,
};
pub use resources::{
    DEFAULT_SCREEN_CAMERA_FOV, MAX_RESOURCE_SCREENS, MAX_SCREEN_CAMERA_FOV, MAX_SCREEN_SIZE, MAX_SCREEN_TOPICS,
    MIN_SCREEN_CAMERA_FOV, RESOURCE_SCREEN_ENTRY_LEN, RESOURCE_SCREENS_BODY_LEN, RESOURCE_SCREENS_PER_PACKET,
    SCREEN_CAMERA, SCREEN_PAGE, TEXTURE_SCREEN, put_resource_screen_entry, screen_camera_ok,
};
pub use resources::{
    EFFECT_GLOW, EFFECT_OPACITY, EFFECT_OVERLAY, EFFECT_OVERLAY_LEN, EFFECT_PROPERTY_NAMES, EFFECT_SCROLL, EFFECT_TINT,
    EFFECT_UV_OFFSET, EFFECT_UV_SCALE, EFFECT_VALUE_FIELDS, EFFECT_VALUES_LEN, EffectOverlay, EffectValues,
    MAX_EFFECT_CHANGE_MS, MAX_RESOURCE_EFFECTS, MAX_RUNNING_RESOURCE_EFFECTS, RESOURCE_EFFECTS_BODY_LEN,
    RESOURCE_LOOKS_EFFECT_BITS_LEN, ResourceEffectEntry, effect_properties_error, put_resource_effect_entry,
    resource_effect_entries, resource_effect_entry_len,
};
pub use resources::{HUD_FLAG_CHAT, MAX_HUD_PAGES, MAX_HUD_TOPICS};
pub use resources::{
    MAX_ANIMATION_BLOCK_CLIPS, MAX_RESOURCE_ANIMATION_BLOCKS, MAX_RUNNING_ANIMATION_CLIPS,
    RESOURCE_ANIMATION_ENTRY_LEN, RESOURCE_ANIMATIONS_BODY_LEN, put_resource_animation_entry,
};
pub use resources::{MAX_AUDIO_FILE_SIZE, MAX_IMAGE_FILE_SIZE, client_audio_path_str_ok, client_file_size_limit};
pub use ui::{
    ACTION_DESCRIPTION_LEN, ACTION_NAME_LEN, ACTION_PROMPT_TEXT_LEN, CHAT_BUBBLE_MAX_MS, CHAT_BUBBLE_TEXT_LEN,
    CHAT_COLOR_DEFAULT, CHAT_SEGMENTS, ChatSegment, DIALOG_BODY_LEN, DIALOG_BUTTON_LEN, DIALOG_FORM,
    DIALOG_FORM_VALUES_LEN, DIALOG_INPUT, DIALOG_INPUT_LEN, DIALOG_LIST, DIALOG_MESSAGE, DIALOG_NO_ITEM, DIALOG_TABLE,
    DIALOG_TITLE_LEN, FORM_FIELD_CHECKBOX, FORM_FIELD_NUMBER, FORM_FIELD_SELECT, FORM_FIELD_SLIDER, FORM_FIELD_TEXT,
    FORM_MIN_STEP, FORM_STEP_TOLERANCE, FormAnswerValue, FormFieldBody, GAME_HUD_ALL, GAME_HUD_ARMOR, GAME_HUD_BREATH,
    GAME_HUD_CLOCK, GAME_HUD_COMPONENTS, GAME_HUD_HEALTH, GAME_HUD_MONEY, GAME_HUD_RADAR, GAME_HUD_RADIO,
    GAME_HUD_WANTED, GAME_HUD_WEAPON, GAME_HUD_ZONE_NAME, HUD_ANNOUNCEMENT_MAX_MS, HUD_ANNOUNCEMENT_SUBTITLE_LEN,
    HUD_ANNOUNCEMENT_TITLE_LEN, HUD_ARRANGEMENT_GAME, HUD_COLOR_THEME, HUD_COUNTDOWN_LABEL_LEN, HUD_COUNTDOWN_MAX_MS,
    HUD_GAUGE_LABEL_LEN, HUD_GAUGE_SLOTS, HUD_KILL_FEED_ENTRIES, HUD_KILL_FEED_SHOW_MS, HUD_NOTIFICATION_ENTRIES,
    HUD_NOTIFICATION_MAX_MS, HUD_NOTIFICATION_TEXT_LEN, HUD_PLACE_BOTTOM_CENTER, HUD_PLACE_TOP_CENTER,
    HUD_PLACE_TOP_LEFT, HUD_PROGRESS_FULL, HUD_PROGRESS_LABEL_LEN, HUD_PROGRESS_MAX_MS, HUD_SHOW_ALWAYS,
    HUD_SPEEDOMETER_LOCKED, HUD_SPEEDOMETER_NO_FUEL, HUD_SPEEDOMETER_NO_LOCK, HUD_SPEEDOMETER_UNLOCKED,
    HUD_STATUS_LABEL_LEN, HUD_STATUS_SLOTS, HUD_STATUS_TEXT_LEN, MARKER_TEXT_LEN, MAX_DIALOG_ITEMS, MAX_FORM_FIELDS,
    MAX_FORM_LABEL_LEN, MAX_FORM_NUMBER, MAX_FORM_OPTIONS, MAX_FORM_TEXT_LEN, MAX_MENU_DESCRIPTION_LEN, MAX_MENU_ITEMS,
    MAX_MENU_LABEL_LEN, MAX_MENU_VALUE_LEN, MAX_NAMETAG_DISTANCE, MAX_TABLE_CELL_LEN, MAX_TABLE_COLUMNS,
    MAX_TABLE_ROWS, MENU_INPUT_BACK, MENU_INPUT_HOVER, MENU_INPUT_SELECT, MENU_ITEM_DISABLED, MENU_ITEM_SUBMENU,
    MENU_NO_ITEM, MONEY_FONT_MONO, MONEY_FONT_OXANIUM, MONEY_FONT_TEXT, NAMETAG_DEFAULT_DISTANCE, NAMETAG_TEXT_LEN,
    OFFER_DURATION_MAX_MS, OFFER_DURATION_MIN_MS, OFFER_TEXT_LEN, PLATFORM_ACTIONS, PLAYER_COLOR_DEFAULT,
    PLAYER_LIST_PING_MAX_ROWS, RADAR_GRADIENT_DIAGONAL, RADAR_GRADIENT_HORIZONTAL, RADAR_GRADIENT_VERTICAL,
    RADAR_SHAPE_CIRCLE, RADAR_SHAPE_SQUARE, TABLE_ALIGN_CENTER, TABLE_ALIGN_LEFT, TABLE_ALIGN_RIGHT,
    TABLE_COLUMN_TITLE_LEN, TABLE_ROWS_BODY_LEN, UI_COLOR_MAX, UI_ICON_NONE, UI_ICONS, UI_LABEL_LEN,
    UI_WIDGET_ANNOUNCEMENT, UI_WIDGET_CHAT, UI_WIDGET_CORNER_LABEL, UI_WIDGET_COUNTDOWN, UI_WIDGET_KILL_FEED,
    UI_WIDGET_NAMETAGS, UI_WIDGET_PLAYER_LIST, UI_WIDGET_SPEEDOMETER, UI_WIDGET_STATUS, VOICE_PLACE_BOTTOM_LEFT,
    VOICE_PLACE_TOP, chat_segments_ok, form_number_on_grid, marker_ok, nametag_distance_ok, player_color_ok,
    put_form_field, put_menu_item, put_table_cell, read_form_answer,
};
#[cfg(test)]
use ui::{PKT_ACTION_INPUT, PKT_PLATFORM_KEYS};
pub(crate) use vehicles::damage_status_ok;
pub use vehicles::{
    HANDLING_ABS, HANDLING_DRIVE_TYPE, HANDLING_GEARS, HANDLING_HANDBRAKE_REAR_WHEEL_STEER, HANDLING_MIN_SPRING,
    HANDLING_MIN_SUSPENSION_FORCE, HANDLING_PROPERTIES, HANDLING_RANGES, HANDLING_STEER_REAR_WHEELS,
    HANDLING_SUSPENSION_FORCE, HANDLING_SUSPENSION_LOWER, HANDLING_SUSPENSION_UPPER, HYDRAULICS_POSED,
    HYDRAULICS_RAISED, MAX_VEHICLE_COMPONENT, MAX_VEHICLE_DIRT, MAX_VEHICLE_MODEL, MAX_VEHICLE_NITRO,
    MAX_VEHICLE_PAINTJOBS, MAX_VEHICLE_SHOT_RAYS, MIN_VEHICLE_COMPONENT, MIN_VEHICLE_MODEL, OCCUPANCY_DENY,
    OCCUPANCY_ENTER, OCCUPANCY_EXIT, OCCUPANCY_JACKED, OCCUPANCY_WARP, Ray, TRAIN_MAX_SPEED, TRAIN_STATE_CLOCKWISE,
    TRAIN_STATE_DERAILED, TRAIN_STATE_NO_DERAIL, TRAIN_STATE_SPEED, TRAIN_TRACKS, TUNING_UNSET,
    VEHICLE_COMPONENT_SLOTS, VEHICLE_CONTROL_ENGINE, VEHICLE_CONTROL_LIGHTS, VEHICLE_CONTROL_LOCK,
    VEHICLE_DEATH_DROWNED, VEHICLE_DEATH_EXPLODED, VEHICLE_DOOR_COUNT, VEHICLE_DOOR_OPEN, VEHICLE_FLAG_DERAILED,
    VEHICLE_FLAG_HANDBRAKE, VEHICLE_FLAG_HELD, VEHICLE_FLAG_HOP_JUMP, VEHICLE_FLAG_HORN, VEHICLE_FLAG_SEARCHLIGHT,
    VEHICLE_FLAG_SIREN, VEHICLE_FLAG_WATER_CANNON, VEHICLE_FLAGS_MASK, VEHICLE_FULL_HEALTH, VEHICLE_GEAR_POSITION,
    VEHICLE_GEAR_UP, VEHICLE_LIGHTS_MASK, VEHICLE_MAX_COLOR, VEHICLE_MAX_DOOR_STATE, VEHICLE_MAX_EXTRA,
    VEHICLE_MAX_FLIGHT_CONTROL, VEHICLE_MAX_HEALTH, VEHICLE_MAX_HOP, VEHICLE_MAX_HYDRAULIC_AXIS,
    VEHICLE_MAX_HYDRAULICS, VEHICLE_MAX_LEAN_ANGLE, VEHICLE_MAX_MOVE_SPEED, VEHICLE_MAX_PANEL_STATE, VEHICLE_MAX_PART,
    VEHICLE_MAX_PEDAL, VEHICLE_MAX_RAIL, VEHICLE_MAX_ROTOR, VEHICLE_MAX_STEER_ANGLE, VEHICLE_MAX_TURN_SPEED,
    VEHICLE_MAX_TURRET_PITCH, VEHICLE_MAX_TURRET_YAW, VEHICLE_MAX_WHEEL_STATE, VEHICLE_NO_EXTRA, VEHICLE_PANELS,
    VEHICLE_PARAM_ALARM, VEHICLE_PARAM_DAMAGE_PROOF, VEHICLE_PARAM_ENGINE, VEHICLE_PARAM_HAS_SIREN,
    VEHICLE_PARAM_LIGHTS, VEHICLE_PARAM_LOCKED, VEHICLE_PARAM_MAGNET, VEHICLE_PARAM_OBJECTIVE, VEHICLE_PARAM_SIREN,
    VEHICLE_PARAM_SMALL_MAGNET, VEHICLE_PLATE_LEN, VEHICLE_ROT_NORM_TOLERANCE, VEHICLE_TRANSFORM_FROZEN,
    VEHICLE_TRANSFORM_INTERIOR, VEHICLE_TRANSFORM_MOVE, VEHICLE_TRANSFORM_POS, VEHICLE_TRANSFORM_RAIL,
    VEHICLE_TRANSFORM_ROT, VEHICLE_TRANSFORM_TURN, VEHICLE_TUNING_NITRO_HOLD, VEHICLE_TUNING_TAXI_LIGHT,
    VEHICLE_WHEELS_KNOWN, VehicleDamageStatus, VehicleState, handling_suspension_ok, handling_value_ok, handling_whole,
    plate_is_valid, vehicle_health_ok, vehicle_max_part, vehicle_state_ok,
};
pub use world::{
    ACTOR_AIM_NONE, ACTOR_AIM_PLAYER, ACTOR_AIM_POINT, ACTOR_DEAD, ACTOR_FIRING, ACTOR_VULNERABLE, AMMO_CLIP_UNSET,
    ATTACH_ACTOR, ATTACH_NONE, ATTACH_OBJECT, ATTACH_PLAYER, BLIP_PULSE, BLIP_SHORT_RANGE, BUILDING_ANY_MODEL,
    CHECKPOINT_AIR, CHECKPOINT_AIR_FINISH, CHECKPOINT_NORMAL, CHECKPOINT_RACE, CHECKPOINT_RACE_FINISH, COLSHAPE_BOX,
    COLSHAPE_CYLINDER, COLSHAPE_MAX_POINTS, COLSHAPE_MAX_SIZE, COLSHAPE_PART_POINTS, COLSHAPE_POLYGON, COLSHAPE_SPHERE,
    DEFAULT_MINUTE_MS, ENTITY_ACTOR, ENTITY_OBJECT, ENTITY_PLAYER, ENTITY_TEXTURE_ENTRY_LEN, ENTITY_TEXTURES_BODY_LEN,
    ENTITY_VEHICLE, GAME_DRAW_DISTANCE, GAME_MODEL_HOURS, GARAGE_COUNT, LABEL_TEXT_LEN, MAX_ACTOR_HEADING,
    MAX_ANY_MODEL_REMOVAL_RADIUS, MAX_BLIP_SIZE, MAX_BLIP_SPRITE, MAX_BUILDING_MODEL, MAX_BUILDING_REMOVAL_RADIUS,
    MAX_CHECKPOINT_RADIUS, MAX_EFFECT, MAX_EFFECT_DURATION_MS, MAX_EFFECT_OFFSET, MAX_ENTITY_EFFECTS,
    MAX_ENTITY_TEXTURES, MAX_LABEL_DRAW_DISTANCE, MAX_MINUTE_MS, MAX_MODEL_DRAW_DISTANCE, MAX_MODEL_DRAW_DISTANCES,
    MAX_MODEL_HOUR_OFF, MAX_MODEL_HOUR_ON, MAX_MODEL_HOURS, MAX_MODEL_MATERIALS, MAX_MODEL_PHYSICS, MAX_OBJECT_BONE,
    MAX_OBJECT_MATERIAL_SLOT, MAX_OBJECT_MATERIALS, MAX_OBJECT_MODEL, MAX_OBJECT_MOVE_MS, MAX_OBJECT_OFFSET,
    MAX_OBJECT_RADIUS, MAX_OBJECT_ROTATION, MAX_OBJECT_SCALE, MAX_SEA_LEVEL, MAX_TIME_HOURS, MAX_TIME_MINUTES,
    MAX_WAYPOINT_COORD, MAX_WEATHER, MAX_WORLD_MARKER_SIZE, MIN_BLIP_SIZE, MIN_MINUTE_MS, MIN_MODEL_DRAW_DISTANCE,
    MIN_OBJECT_SCALE, MIN_SEA_LEVEL, MODEL_DRAW_DISTANCE_ENTRY_LEN, MODEL_DRAW_DISTANCES_BODY_LEN,
    MODEL_DRAW_DISTANCES_PER_PACKET, MODEL_HOURS_BODY_LEN, MODEL_HOURS_ENTRY_LEN, MODEL_HOURS_PER_PACKET,
    MODEL_PHYSICS_BODY_LEN, MODEL_PHYSICS_ENTRY_LEN, MODEL_PHYSICS_FIXED, MODEL_PHYSICS_MASS, MODEL_PHYSICS_PER_PACKET,
    MODEL_PHYSICS_PROPERTIES, MODEL_PHYSICS_VALUES, ModelPhysics, ObjectMaterial, SATCHEL_OBJECT_MODEL,
    TEXTURE_TARGET_MATERIAL, TEXTURE_TARGET_NAME, TEXTURE_TARGET_PAINTJOB, actor_heading_ok, blip_ok,
    building_removal_ok, checkpoint_ok, colshape_points_ok, colshape_shape_ok, effect_ok, gang_zone_ok,
    is_actor_weapon, label_ok, model_draw_distance_ok, model_hours_ok, object_materials_ok, object_offset_ok,
    object_rotation_ok, object_scale_ok, put_entity_texture_entry, put_model_draw_distance_entry,
    put_model_hours_entry, put_model_physics_entry, sea_level_ok, waypoint_ok, world_marker_ok,
};
pub use world::{
    ANIMATION_REPLACEMENT_ENTRY_LEN, ANIMATION_REPLACEMENTS_BODY_LEN, GAME_ANIM_BLOCK_LEN, GAME_ANIM_CLIP_LEN,
    MAX_ANIMATION_REPLACEMENTS, game_anim_block_str_ok, game_anim_clip_str_ok, put_animation_replacement_entry,
};
pub use world::{Ceilings, MAX_CEILING, ceilings_ok};
pub use world::{GAME_SPEED, MAX_GAME_SPEED, MIN_GAME_SPEED, game_speed_ok};
pub use world::{
    MAX_SURFACE_PROPERTIES, MAX_SURFACE_WET_GRIP, SURFACE_ADHESIONS, SURFACE_BULLET_EFFECTS,
    SURFACE_PROPERTIES_BODY_LEN, SURFACE_PROPERTIES_ENTRY_LEN, SURFACE_PROPERTIES_PER_PACKET, SURFACE_SKIDMARKS,
    SURFACE_SWITCH_COUNT, SURFACE_SWITCHES, SurfaceProperties, put_surface_properties_entry,
    surface_properties_entries,
};
pub use world::{
    MAX_WORLD_WEAPON_INTERVAL_MS, MIN_WORLD_WEAPON_INTERVAL_MS, WORLD_WEAPON_AIM_NONE, WORLD_WEAPON_AIM_PLAYER,
    WORLD_WEAPON_AIM_POINT, WORLD_WEAPON_AIM_VEHICLE, WorldWeaponAim, world_weapon_ok,
};
pub use world::{PedestrianLight, TRAFFIC_CYCLE_MS, TrafficLight, TrafficLights};
pub use world::{WORLD_MARKER_ARROW, WORLD_MARKER_CORONA, WORLD_MARKER_CYLINDER, WORLD_MARKER_RING};
pub use world::{
    WORLD_PROPERTIES, WORLD_PROPERTY_CARS_ON_WATER, WORLD_PROPERTY_FLYING_CARS, WORLD_PROPERTY_HIGH_BUNNY_HOP,
    WORLD_PROPERTY_HIGH_JUMP,
};
/// A `ReliableBundle`'s `packet_id`, `event_id` and `count`.
pub const RELIABLE_BUNDLE_HEADER_LEN: usize = 1 + 4 + 1;
/// What each packet adds to a `ReliableBundle` besides its own bytes: its `u16` length.
pub const RELIABLE_BUNDLE_ITEM_LEN: usize = 2;
/// Most packets one `ReliableBundle` carries: `count` is a `u8`.
pub const RELIABLE_BUNDLE_MAX_COUNT: usize = u8::MAX as usize;

/// How a relayed player stands to the recipient, stamped per recipient. `rev` orders it across packets of any lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Relation {
    pub rev: u32,
    pub teammate: bool,
}

fn wr_relation(b: &mut Writer, r: &Relation) {
    b.put(r.rev);
    b.u8(r.teammate as u8);
}

/// Where a relayed shot's recipient stood at the moment its shooter saw, stamped per recipient: it stands there for the
/// ray.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShotRewind {
    /// Its body on foot.
    Body([f32; 3]),
    /// The vehicle it sits in (id, life) and its pose, carrying it along.
    Vehicle {
        id: u32,
        epoch: u8,
        pos: [f32; 3],
        rot: [f32; 4],
    },
}

const SHOT_REWIND_NONE: u8 = 0;
const SHOT_REWIND_BODY: u8 = 1;
const SHOT_REWIND_VEHICLE: u8 = 2;

fn wr_shot_rewind(b: &mut Writer, rewind: Option<&ShotRewind>) {
    let (kind, pos, id, epoch, rot) = match rewind {
        None => (SHOT_REWIND_NONE, [0.0; 3], 0, 0, [0.0; 4]),
        Some(&ShotRewind::Body(pos)) => (SHOT_REWIND_BODY, pos, 0, 0, [0.0; 4]),
        Some(&ShotRewind::Vehicle { id, epoch, pos, rot }) => (SHOT_REWIND_VEHICLE, pos, id, epoch, rot),
    };
    b.u8(kind);
    b.vec3(&pos);
    b.put(id);
    b.u8(epoch);
    for c in rot {
        b.put(c);
    }
}
const PKT_RELIABLE_BUNDLE: u8 = 0xA3;
pub const DRIVEBY_WEAPON_COUNT: usize = 12;

/// Fixed nickname field width (bytes): the longest name the contract allows, 32 characters of up to 2 bytes or fewer
/// wider ones. Null-padded — keeps packets fixed-size and the protocol enums `Copy`.
pub const NAME_LEN: usize = 64;

/// Fixed chat-text field width (bytes). Null-padded; same fixed-size rationale.
/// Sized to hold the client's 256-char input limit even in multi-byte scripts.
pub const CHAT_LEN: usize = 1024;
pub const UI_WIDGET_GAUGES: u16 = 1 << 8;
const UI_WIDGET_DEFAULT: u16 = (UI_WIDGET_GAUGES << 1) - 1;
/// The name of the vehicle the player enters. Off by default.
pub const GAME_HUD_VEHICLE_NAME: u16 = 1 << 8;
const GAME_HUD_DEFAULT: u16 = GAME_HUD_ALL & !GAME_HUD_VEHICLE_NAME;
pub const RADAR_SHAPE_RECT_BEVEL: u8 = 2;
pub const RADAR_SHAPE_RECT_ROUND: u8 = 3;
pub const HUD_SHOW_CONTEXT: u8 = 1;
pub const HUD_ARRANGEMENT_COLUMN: u8 = 1;
/// How far the radar sees, in percent of the game's own range.
pub const RADAR_ZOOM_MIN: u8 = 50;
pub const RADAR_ZOOM_MAX: u8 = 200;
/// How the radar turns: with the camera, or with the north always up.
pub const RADAR_ROTATION_CAMERA: u8 = 0;
pub const RADAR_ROTATION_NORTH: u8 = 1;
/// The widest frame of that radar, in pixels at a screen height of 1080.
pub const RADAR_FRAME_MAX: u8 = 8;
/// How the frame runs from its color to its end color.
pub const RADAR_GRADIENT_NONE: u8 = 0;
pub const RADAR_GRADIENT_AROUND: u8 = 4;
/// The face the built-in UI writes the money in: the theme's strong or regular face, the mono face, or one of the
/// display faces the client ships.
pub const MONEY_FONT_STRONG: u8 = 0;
pub const MONEY_FONT_TEKO: u8 = 4;
pub const HUD_PLACE_TOP_RIGHT: u8 = 2;
pub const HUD_PLACE_BOTTOM_LEFT: u8 = 3;
pub const HUD_PLACE_BOTTOM_RIGHT: u8 = 5;
/// Where the game itself draws each component.
const GAME_HUD_PLACE_DEFAULT: [u8; GAME_HUD_COMPONENTS] = [
    HUD_PLACE_BOTTOM_LEFT,  // radar
    HUD_PLACE_TOP_RIGHT,    // health
    HUD_PLACE_TOP_RIGHT,    // armor
    HUD_PLACE_TOP_RIGHT,    // breath
    HUD_PLACE_TOP_RIGHT,    // money
    HUD_PLACE_TOP_RIGHT,    // weapon
    HUD_PLACE_TOP_RIGHT,    // wanted
    HUD_PLACE_BOTTOM_RIGHT, // zone name
    HUD_PLACE_BOTTOM_RIGHT, // vehicle name
    HUD_PLACE_TOP_RIGHT,    // clock
    HUD_PLACE_BOTTOM_LEFT,  // radio station
];
/// The size of a component, in percent of the game's own.
pub const GAME_HUD_SCALE_MIN: u8 = 75;
pub const GAME_HUD_SCALE_MAX: u8 = 150;
pub const SPEED_UNIT_KMH: u8 = 0;
pub const SPEED_UNIT_MPH: u8 = 1;
/// Where the client's voice transmit indicator stands.
pub const VOICE_PLACE_BOTTOM: u8 = 0;
pub const VOICE_PLACE_BOTTOM_RIGHT: u8 = 3;
/// The looks a HUD widget can take.
pub const HUD_STYLE_RAIL: u8 = 0;
pub const HUD_STYLE_CHIP: u8 = 1;
pub const HUD_STYLE_BOARD: u8 = 2;
pub const UI_FONT_SANS: u8 = 0;
pub const UI_FONT_MONO: u8 = 1;
pub const UI_FONT_SIZE_MIN: u8 = 10;
pub const UI_FONT_SIZE_MAX: u8 = 48;
pub const UI_CHAT_ROWS_MIN: u8 = 1;
pub const UI_CHAT_ROWS_MAX: u8 = 40;
pub const UI_CHAT_WIDTH_MIN: f32 = 0.1;

/// The look of the built-in UI, server-wide. `chat_width` is a share of the screen; `font_size` is in pixels at 1080p
/// and scales with the screen height; `opacity` applies to panel backgrounds; `glow` scales the glow of the line,
/// 0 is none; the line runs from `color_line` to `color_accent`; colors are 0xRRGGBB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiTheme {
    pub widgets: u16,
    /// The components of the game's own HUD the theme shows, `GAME_HUD_*`.
    pub game_hud: u16,
    /// Of those, the ones the built-in UI draws in place of the game.
    pub game_hud_core: u16,
    /// Where each component stands, `HUD_PLACE_*`.
    pub game_hud_place: [u8; GAME_HUD_COMPONENTS],
    /// The size of each component, in percent.
    pub game_hud_scale: [u8; GAME_HUD_COMPONENTS],
    /// The radar the built-in UI draws: its shape, `RADAR_SHAPE_*`.
    pub radar_shape: u8,
    /// The width of its frame, 0 is none.
    pub radar_frame: u8,
    /// `RADAR_GRADIENT_*`.
    pub radar_frame_gradient: u8,
    pub color_radar_frame: u32,
    pub color_radar_frame_end: u32,
    /// The money's face in the built-in UI, `MONEY_FONT_*`.
    pub font_money: u8,
    /// When the components of the game's HUD show, `HUD_SHOW_*`.
    pub hud_show: u8,
    /// How they stand in their own places, `HUD_ARRANGEMENT_*`.
    pub hud_arrangement: u8,
    /// How far the radar sees, `RADAR_ZOOM_MIN..=RADAR_ZOOM_MAX` percent of the game's range.
    pub radar_zoom: u8,
    /// Whether the player's key may zoom the radar out for a while: 0 or 1.
    pub radar_zoom_out: u8,
    /// `RADAR_ROTATION_*`.
    pub radar_rotation: u8,
    /// Whether the player list shows the ping column: 0 or 1.
    pub player_list_ping: u8,
    pub font: u8,
    pub font_size: u8,
    pub chat_rows: u8,
    pub style_kill_feed: u8,
    pub style_status: u8,
    pub style_countdown: u8,
    pub style_game_hud: u8,
    pub speed_unit: u8,
    pub voice_place: u8,
    pub chat_width: f32,
    pub opacity: f32,
    pub glow: f32,
    pub color_text: u32,
    pub color_name: u32,
    pub color_time: u32,
    pub color_line: u32,
    pub color_accent: u32,
    pub color_panel: u32,
    pub color_icon: u32,
    pub color_health: u32,
    pub color_armor: u32,
    pub color_breath: u32,
    pub color_money: u32,
    /// The corner label: its name in `color_text`, then in `color_accent`. Both empty show the DarqlineMP wordmark.
    pub label: [u8; UI_LABEL_LEN],
    pub label_accent: [u8; UI_LABEL_LEN],
    /// What stands after the name; empty shows the player's nick.
    pub label_note: [u8; UI_LABEL_LEN],
}

// Valid UTF-8 on one line, NUL-padded after its text, with room for that NUL.
fn ui_label_ok(field: &[u8; UI_LABEL_LEN]) -> bool {
    let len = field.iter().position(|&b| b == 0).unwrap_or(UI_LABEL_LEN);
    len < UI_LABEL_LEN
        && field[len..].iter().all(|&b| b == 0)
        && std::str::from_utf8(&field[..len]).is_ok_and(|text| !text.chars().any(char::is_control))
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            widgets: UI_WIDGET_DEFAULT,
            game_hud: GAME_HUD_DEFAULT,
            game_hud_core: GAME_HUD_ALL,
            game_hud_place: GAME_HUD_PLACE_DEFAULT,
            game_hud_scale: [100; GAME_HUD_COMPONENTS],
            radar_shape: RADAR_SHAPE_RECT_BEVEL,
            radar_frame: 4,
            radar_frame_gradient: RADAR_GRADIENT_NONE,
            color_radar_frame: 0x03040A,
            color_radar_frame_end: 0xB548FF,
            font_money: MONEY_FONT_STRONG,
            hud_show: HUD_SHOW_CONTEXT,
            hud_arrangement: HUD_ARRANGEMENT_COLUMN,
            radar_zoom: 100,
            radar_zoom_out: 1,
            radar_rotation: RADAR_ROTATION_CAMERA,
            player_list_ping: 1,
            font: UI_FONT_SANS,
            font_size: 18,
            chat_rows: 10,
            style_kill_feed: HUD_STYLE_RAIL,
            style_status: HUD_STYLE_RAIL,
            style_countdown: HUD_STYLE_CHIP,
            style_game_hud: HUD_STYLE_RAIL,
            speed_unit: SPEED_UNIT_KMH,
            voice_place: VOICE_PLACE_BOTTOM,
            chat_width: 0.42,
            opacity: 0.72,
            glow: 1.0,
            color_text: 0xF2F4FF,
            color_name: 0x7DB4FF,
            color_time: 0xA4A9C4,
            color_line: 0x009DFF,
            color_accent: 0xB548FF,
            color_panel: 0x03040A,
            color_icon: 0xF2F4FF,
            color_health: 0xB548FF,
            color_armor: 0xF2F4FF,
            color_breath: 0x009DFF,
            color_money: 0x6BE38A,
            label: [0; UI_LABEL_LEN],
            label_accent: [0; UI_LABEL_LEN],
            label_note: [0; UI_LABEL_LEN],
        }
    }
}

impl UiTheme {
    /// Whether every field is in its range (NaN fails).
    pub fn is_valid(&self) -> bool {
        let share = 0.0..=1.0;
        self.game_hud & !GAME_HUD_ALL == 0
            && self.game_hud_core & !GAME_HUD_ALL == 0
            && self.radar_shape <= RADAR_SHAPE_RECT_ROUND
            && self.radar_frame <= RADAR_FRAME_MAX
            && self.radar_frame_gradient <= RADAR_GRADIENT_AROUND
            && self.font_money <= MONEY_FONT_TEKO
            && self.hud_show <= HUD_SHOW_CONTEXT
            && self.hud_arrangement <= HUD_ARRANGEMENT_COLUMN
            && (RADAR_ZOOM_MIN..=RADAR_ZOOM_MAX).contains(&self.radar_zoom)
            && self.radar_zoom_out <= 1
            && self.radar_rotation <= RADAR_ROTATION_NORTH
            && self.player_list_ping <= 1
            && self.game_hud_place.iter().all(|&place| place <= HUD_PLACE_BOTTOM_RIGHT)
            && self
                .game_hud_scale
                .iter()
                .all(|scale| (GAME_HUD_SCALE_MIN..=GAME_HUD_SCALE_MAX).contains(scale))
            && self.style_game_hud <= HUD_STYLE_BOARD
            && self.font <= UI_FONT_MONO
            && (UI_FONT_SIZE_MIN..=UI_FONT_SIZE_MAX).contains(&self.font_size)
            && (UI_CHAT_ROWS_MIN..=UI_CHAT_ROWS_MAX).contains(&self.chat_rows)
            && self.style_kill_feed <= HUD_STYLE_BOARD
            && self.style_status <= HUD_STYLE_BOARD
            && self.style_countdown <= HUD_STYLE_BOARD
            && self.speed_unit <= SPEED_UNIT_MPH
            && self.voice_place <= VOICE_PLACE_BOTTOM_RIGHT
            && ui_label_ok(&self.label)
            && ui_label_ok(&self.label_accent)
            && ui_label_ok(&self.label_note)
            && (UI_CHAT_WIDTH_MIN..=1.0).contains(&self.chat_width)
            && share.contains(&self.opacity)
            && share.contains(&self.glow)
            && [
                self.color_text,
                self.color_name,
                self.color_time,
                self.color_line,
                self.color_accent,
                self.color_panel,
                self.color_icon,
                self.color_health,
                self.color_armor,
                self.color_breath,
                self.color_money,
                self.color_radar_frame,
                self.color_radar_frame_end,
            ]
            .iter()
            .all(|&c| c <= UI_COLOR_MAX)
    }
}

/// Animation lib/name field width: NUL-padded ASCII; longer names are REJECTED, so the terminating NUL always
/// survives.
pub const ANIM_NAME_LEN: usize = 32;
pub const ATTACH_VEHICLE: u8 = 2;

/// Kick-reason field width: NUL-padded UTF-8, decoded lossy. Longer reasons are rejected, not truncated.
pub const KICK_REASON_LEN: usize = 64;

/// The wire's "no vehicle" id of a projectile's launcher or locked target.
pub const NO_VEHICLE: u32 = u32::MAX;

/// An optional vehicle reference on the wire: `[u32 id][u8 epoch]`, `NO_VEHICLE` and 0 when absent.
fn put_vehicle_ref(b: &mut Writer, r: Option<(u32, u8)>) {
    let (id, epoch) = r.unwrap_or((NO_VEHICLE, 0));
    b.put(id);
    b.u8(epoch);
}

/// An optional player reference on the wire: `[u8 present][u32 id][u32 token]`, zeros when absent.
fn put_player_ref(b: &mut Writer, r: Option<(u32, u32)>) {
    let (id, token) = r.unwrap_or((0, 0));
    b.u8(u8::from(r.is_some()));
    b.put(id);
    b.put(token);
}

/// The mirror of `Reader`: each write appends the next field in wire order, so the length of a packet is what its encode
/// writes.
#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    /// A packet: its id, then its fields. It starts with room for nine packets in ten, the frames and syncs among them,
    /// so most take one allocation; a longer one grows. The bytes live only until they are sent.
    fn new(id: u8) -> Self {
        const START_CAPACITY: usize = 256;
        let mut b = Vec::with_capacity(START_CAPACITY);
        b.push(id);
        Self(b)
    }

    fn finish(self) -> Vec<u8> {
        self.0
    }

    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }

    /// A little-endian number of the width of its type.
    fn put(&mut self, v: impl Le) {
        v.write_le(&mut self.0);
    }

    fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }

    /// The low three bytes of `v`, little-endian: an RGB color.
    fn u24(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes()[..3]);
    }

    fn vec3(&mut self, v: &[f32; 3]) {
        for x in v {
            self.put(x);
        }
    }

    /// A position in fixed point: three i24 of `1 / POSITION_SCALE` m.
    fn position(&mut self, v: &[f32; 3]) {
        for x in v {
            let q = fixed::steps(*x, POSITION_SCALE, fixed::I24_MIN, fixed::I24_MAX);
            self.0.extend_from_slice(&q.to_le_bytes()[..3]);
        }
    }

    /// `v` in steps of `1 / scale` in an i16.
    fn fixed_i16(&mut self, v: f32, scale: f32) {
        self.put(fixed::steps(v, scale, i16::MIN.into(), i16::MAX.into()) as i16);
    }

    /// `v` in steps of `1 / scale` in a u16.
    fn fixed_u16(&mut self, v: f32, scale: f32) {
        self.put(fixed::steps(v, scale, 0, u16::MAX.into()) as u16);
    }

    /// `v` in steps of `1 / scale` in an i8.
    fn fixed_i8(&mut self, v: f32, scale: f32) {
        self.put(fixed::steps(v, scale, i8::MIN.into(), i8::MAX.into()) as i8);
    }

    /// `v` in steps of `1 / scale` in a u8.
    fn fixed_u8(&mut self, v: f32, scale: f32) {
        self.u8(fixed::steps(v, scale, 0, u8::MAX.into()) as u8);
    }

    /// A heading in 1/65536 of `full_turn`.
    fn turn(&mut self, v: f32, full_turn: f32) {
        self.put(fixed::turn_steps(v, full_turn));
    }
}

/// A number `Writer::put` takes: written little-endian in the width of its type.
trait Le: Copy {
    fn write_le(self, out: &mut Vec<u8>);
}

macro_rules! le {
    ($($t:ty),*) => {
        $(impl Le for $t {
            fn write_le(self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        })*
    };
}
le!(u8, i8, u16, i16, u32, i32, u64, i64, f32, f64);

impl<T: Le> Le for &T {
    fn write_le(self, out: &mut Vec<u8>) {
        (*self).write_le(out);
    }
}

/// A cursor over one payload: each read takes the next field in wire order, and `finish` confirms nothing is left, so
/// the length of a packet is what its decode reads.
struct Reader<'a> {
    p: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(p: &'a [u8]) -> Self {
        Self { p, at: 0 }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let bytes = self.p.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(bytes)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    /// The bytes not read yet, all of them.
    fn rest(&mut self) -> &'a [u8] {
        let bytes = &self.p[self.at..];
        self.at = self.p.len();
        bytes
    }

    /// `value` if the whole payload was read.
    fn finish<T>(self, value: T) -> Option<T> {
        (self.at == self.p.len()).then_some(value)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.array::<1>()?[0])
    }

    /// A boolean byte: only 0 or 1; any other value makes the packet malformed.
    fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn i8(&mut self) -> Option<i8> {
        Some(i8::from_le_bytes(self.array()?))
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.array()?))
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.array()?))
    }

    fn vec3(&mut self) -> Option<[f32; 3]> {
        Some([self.f32()?, self.f32()?, self.f32()?])
    }

    /// A position of `Writer::position`.
    fn position(&mut self) -> Option<[f32; 3]> {
        let mut pos = [0.0; 3];
        for v in &mut pos {
            let [a, b, c] = self.array::<3>()?;
            *v = (i32::from_le_bytes([a, b, c, 0]) << 8 >> 8) as f32 / POSITION_SCALE;
        }
        Some(pos)
    }

    fn fixed_i16(&mut self, scale: f32) -> Option<f32> {
        Some(f32::from(self.u16()? as i16) / scale)
    }

    fn fixed_u16(&mut self, scale: f32) -> Option<f32> {
        Some(f32::from(self.u16()?) / scale)
    }

    fn fixed_i8(&mut self, scale: f32) -> Option<f32> {
        Some(f32::from(self.i8()?) / scale)
    }

    fn fixed_u8(&mut self, scale: f32) -> Option<f32> {
        Some(f32::from(self.u8()?) / scale)
    }

    /// A heading of `Writer::turn`, in -full_turn/2..<full_turn/2.
    fn turn(&mut self, full_turn: f32) -> Option<f32> {
        Some(fixed::turn_value(self.u16()?, full_turn))
    }

    /// A point that is there only when `present`: finite and in the world, else all zeros.
    fn point(&mut self, present: bool) -> Option<Option<[f32; 3]>> {
        let pos = self.vec3()?;
        if present {
            (pos.iter().all(|v| v.is_finite()) && pos_in_world(pos)).then_some(Some(pos))
        } else {
            (pos == [0.0; 3]).then_some(None)
        }
    }

    /// A strict 0 / 1 byte; any other value is malformed.
    fn flag(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn name(&mut self) -> Option<[u8; NAME_LEN]> {
        self.array()
    }

    fn chat(&mut self) -> Option<[u8; CHAT_LEN]> {
        self.array()
    }

    fn anim_name(&mut self) -> Option<[u8; ANIM_NAME_LEN]> {
        self.array()
    }

    fn reason(&mut self) -> Option<[u8; KICK_REASON_LEN]> {
        self.array()
    }

    fn relation(&mut self) -> Option<Relation> {
        Some(Relation {
            rev: self.u32()?,
            teammate: self.bool()?,
        })
    }

    /// None for a malformed block (unknown kind, NaN / Inf); Some(None) for no rewind.
    fn shot_rewind(&mut self) -> Option<Option<ShotRewind>> {
        let kind = self.u8()?;
        let pos = self.vec3()?;
        let id = self.u32()?;
        let epoch = self.u8()?;
        let rot = [self.f32()?, self.f32()?, self.f32()?, self.f32()?];
        if !pos.iter().chain(rot.iter()).all(|v| v.is_finite()) {
            return None;
        }
        match kind {
            SHOT_REWIND_NONE => Some(None),
            SHOT_REWIND_BODY => Some(Some(ShotRewind::Body(pos))),
            SHOT_REWIND_VEHICLE => Some(Some(ShotRewind::Vehicle { id, epoch, pos, rot })),
            _ => None,
        }
    }

    /// An optional vehicle extra (`VEHICLE_NO_EXTRA` = none); one past `VEHICLE_MAX_EXTRA` is malformed.
    fn extra(&mut self) -> Option<Option<u8>> {
        match self.u8()? {
            VEHICLE_NO_EXTRA => Some(None),
            extra => (extra <= VEHICLE_MAX_EXTRA).then_some(Some(extra)),
        }
    }

    /// An optional vehicle id (`NO_VEHICLE` = none).
    fn vehicle_id(&mut self) -> Option<Option<u32>> {
        let id = self.u32()?;
        Some((id != NO_VEHICLE).then_some(id))
    }

    /// An optional `(id, epoch)` vehicle reference; an absent one with a non-zero epoch is malformed.
    fn vehicle_ref(&mut self) -> Option<Option<(u32, u8)>> {
        let id = self.vehicle_id()?;
        let epoch = self.u8()?;
        match id {
            Some(id) => Some(Some((id, epoch))),
            None if epoch == 0 => Some(None),
            None => None,
        }
    }

    /// An optional `(id, token)` player reference; a presence byte other than 0 / 1 is malformed, an absent one carries
    /// zeros it does not check.
    fn player_ref(&mut self) -> Option<Option<(u32, u32)>> {
        let present = self.u8()?;
        let (id, token) = (self.u32()?, self.u32()?);
        match present {
            0 => Some(None),
            1 => Some(Some((id, token))),
            _ => None,
        }
    }
}

/// A packet the server accepts from a client: `ClientHello` in the connection's hello frame, the rest as its packets. `PlayerSync` carries a monotonic `seq` and the player's [`Frame`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Inbound {
    // `password_proof`: `password_proof` for the connection's binding, zeros without a password. `credential`: the
    // player's key for this server and its proof for that binding, `HelloCredential::NONE` without one.
    ClientHello {
        version: u16,
        name: [u8; NAME_LEN],
        password_proof: [u8; PASSWORD_PROOF_LEN],
        credential: HelloCredential,
    },
    PlayerSync {
        seq: u32,
        frame: Frame,
    },
    // Chat line on the C->S reliable lane.
    ClientChat {
        event_id: u32,
        text: [u8; CHAT_LEN],
    },
    // Cumulative ack of the server's S->C stream; the server drops everything <= ack.
    ClientAck {
        ack: u32,
    },
    // A resolved instant-hit shot ray. Relayed to others; the server validates origin/finite, never
    // computes the hit. `order` is the sender's monotonic shot counter (receiver-side dup/stale guard).
    WeaponShot {
        order: u32,
        weapon: u32,
        start: [f32; 3],
        end: [f32; 3],
        // The weapon properties revision the sender had applied when it fired (`WeaponProperties.rev`).
        props_rev: u16,
        // What the ray ended on (a claim).
        hit: ShotHit,
    },
    // One volley of the weapon of the vehicle the sender drives: the guns' rays (`order`, `order + 1`, ... in the shot
    // order space of `WeaponShot`) or a Rhino cannon's aim ray. `count` rays are used, the rest are zero. The server
    // checks the seat, the model's weapon, the rays and the cadence, and relays it.
    VehicleShot {
        order: u32,
        vehicle_id: u32,
        count: u8,
        rays: [Ray; MAX_VEHICLE_SHOT_RAYS],
        // As in `WeaponShot`.
        props_rev: u16,
    },
    // Victim-confirmed damage: only the damaged player reports its own. Hitscan damage is correlated with the attacker's
    // `WeaponShot` (`shot_order`); contact damage carries `shot_order = 0` and is validated by proximity/inventory/cadence.
    // Attribution only: visible HP stays victim-reported. The attacker is named by `(attacker_id, attacker_token)`.
    DamageReport(DamageReportBody),
    // The report that leaves the victim at 0 HP, on the C->S reliable lane ahead of its `DeathReport`, so the kill is not
    // lost with a datagram.
    LethalDamageReport {
        event_id: u32,
        report: DamageReportBody,
    },
    // The attacker's own hit on a vulnerable static actor: `amount` is what its game computed, before armor. A bullet
    // names the `WeaponShot` it came from (`shot_order >= 1`), anything else 0. The server validates it and keeps the
    // actor's health.
    ActorDamage {
        actor_id: u32,
        shot_order: u32,
        weapon: u8,
        body_part: u8,
        amount: f32,
    },
    // A local projectile (see `is_projectile_weapon`, `is_vehicle_ordnance`) on the C->S reliable lane. The server
    // validates lifecycle, weapon, inventory or vehicle, origin, velocity, target and cadence, decrements ammo and relays
    // it. `velocity` is the client-resolved move speed, replayed verbatim so arcs match.
    ProjectileCreate {
        event_id: u32,
        weapon: u32,
        origin: [f32; 3],
        velocity: [f32; 3],
        // Rocket orientation (forward = aim), zero for ballistic throws; relayed opaquely.
        forward: [f32; 3],
        // Launched by the vehicle the sender drives, not by the sender on foot.
        from_vehicle: bool,
        // The vehicle (id, life) a heat-seeking rocket locked onto.
        target: Option<(u32, u8)>,
        // The last S->C reliable event the sender had received when it threw: a throw that predates the scope change
        // the server announced is refused (see `DestroySatchels`).
        seen_event: u32,
    },
    // Detonator pressed: receivers detonate the sender's own satchels (spawned from its relayed throws). No position.
    // Validated (lifecycle, inventory, cadence) and relayed as `RemoteSatchelDetonate`.
    SatchelDetonate {
        event_id: u32,
    },
    // Stealth-kill ATTEMPT on `target_id`, only a request: the client neither kills nor presents anything until the
    // server answers. The server re-validates from its own state (both alive, same scope, knife in hand, range, behind the
    // victim, victim pose) and relays acceptance. `target_token` drops a request that raced an id reuse.
    StealthKillRequest {
        event_id: u32,
        target_id: u32,
        target_token: u32,
    },
    // Respawn request, repeated while dead; the server decides by its respawn policy (ADR 0017).
    RespawnRequest,
    // Connect-spawn request, repeated until granted (no reliable lane: its RX resets on reconnect). The spawn is
    // gamemode-gated (ADR 0023): until `ServerApi::spawn_player` armed it, the request only refreshes liveness (the PreSpawn
    // keepalive).
    RequestSpawn,
    // Client-detected pickup touch (outside -> inside); validated against the player's last server-known position.
    PickupTouch {
        event_id: u32,
        pickup_id: u32,
    },
    // A seat request on the C->S reliable event lane (shared `event_id` + `ServerAck`). `seat` 0 is
    // the driver, `1..` a passenger seat. The server validates and answers with `VehicleOccupancy`.
    VehicleEnter {
        event_id: u32,
        vehicle_id: u32,
        seat: u8,
    },
    // The sender left (or cancelled entering) `vehicle_id`, same lane. Ignored unless the sender
    // holds a seat in that vehicle.
    VehicleExit {
        event_id: u32,
        vehicle_id: u32,
    },
    // Vehicle state from its driver or syncer, unreliable; `seq` = the sender's own monotonic sequence.
    VehicleFrame {
        seq: u32,
        vehicle_id: u32,
        state: VehicleState,
    },
    // Our controlled copy of `vehicle_id` blew up or drowned (`cause`); accepted once per life from the driver or
    // syncer. `attacker`: the player the copy names as its last damager (id, token), if any.
    VehicleExplode {
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        cause: u8,
        attacker: Option<(u32, u32)>,
    },
    // The damage status of `vehicle_id` (life `epoch`) changed on the sender's copy while it controls it, on the C->S reliable event lane.
    // `damage_rev` = the last gamemode damage set that copy took.
    VehicleDamage {
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        status: VehicleDamageStatus,
        damage_rev: u16,
    },
    // The driver of `vehicle_id` asks to switch its engine, lights or lock (`control`, one of `VEHICLE_CONTROL_*`) on
    // or off, on the C->S reliable event lane.
    VehicleControl {
        event_id: u32,
        vehicle_id: u32,
        control: u8,
        value: bool,
    },
    // The sender's copy of `trailer` (id, life) hitched to `tractor` (id, life), or came off (`None`), while the sender
    // controls the tractor, on the C->S reliable event lane.
    VehicleTow {
        event_id: u32,
        trailer: (u32, u8),
        tractor: Option<(u32, u8)>,
    },
    // The sender's copy of `vehicle` (id, life) was picked up by the winch of `heli` (id, life), or let go (`None`), while
    // the sender controls the helicopter, on the C->S reliable event lane.
    VehicleWinch {
        event_id: u32,
        vehicle: (u32, u8),
        heli: Option<(u32, u8)>,
    },
    // The sender asks to stop driving `vehicle_id` remotely (its RC), on the C->S reliable event lane.
    VehicleRemoteExit {
        event_id: u32,
        vehicle_id: u32,
    },
    // The sender, on foot, asks to drive RC `vehicle_id` remotely (its key), on the C->S reliable event lane.
    VehicleRemoteEnter {
        event_id: u32,
        vehicle_id: u32,
    },
    // Slash command (leading `/` stripped by the client); routed to the gamemode, never broadcast.
    ClientCommand {
        event_id: u32,
        text: [u8; CHAT_LEN],
    },
    // The key of a declared script action went down or up, on the reliable event lane.
    ActionInput {
        event_id: u32,
        action_id: u32,
        pressed: bool,
    },
    // The player's answer to the open dialog `dialog_id`; `button` 0 = first, 1 = second. `rev` is the version of the table
    // the player saw, 0 for the other kinds.
    DialogResponse {
        event_id: u32,
        dialog_id: u32,
        rev: u32,
        button: u8,
        item: u16,
        text: [u8; DIALOG_INPUT_LEN],
    },
    // The player's answer to the open form `dialog_id`: `count` tagged values, then only padding; none on the second button.
    DialogFormResponse {
        event_id: u32,
        dialog_id: u32,
        button: u8,
        count: u8,
        values: [u8; DIALOG_FORM_VALUES_LEN],
    },
    // What the player of an edit session proposes for an entity of `kind`. The server decides. A polygon colshape's
    // commit carries its points in parts.
    EntityEdit {
        event_id: u32,
        action: u8,
        kind: u8,
        id: u32,
        rev: u32,
        pos: [f32; 3],
        rot: [f32; 3],
        points: EditPoints,
    },
    // A player's action in its Studio (docs/protocol/editor.md §StudioAction), checked by its shape here and by the
    // session in the roster.
    StudioAction {
        event_id: u32,
        action: u8,
        rev: u32,
        target: StudioText<STUDIO_ID_LEN>,
        key: StudioText<STUDIO_ACTION_KEY_LEN>,
        value: StudioValue,
        models: StudioModels,
        entities: StudioEntities,
        pos: [f32; 3],
        rot: [f32; 3],
    },
    // Where the player of an edit session flies its camera: unreliable, latest wins by `seq`.
    EditCamera {
        seq: u32,
        pos: [f32; 3],
        front: [f32; 3],
    },
    // The player moved over an item, picked one or stepped back in the level `menu_id` of its open menu.
    MenuInput {
        event_id: u32,
        menu_id: u32,
        action: u8,
        item: u16,
    },
    // How many rows of other players the player list shows on screen, 0 while it is closed.
    PlayerListShown {
        event_id: u32,
        rows: u16,
    },
    // The player's answer to its open move to another server: 1 takes it, 0 turns it down.
    RedirectResponse {
        event_id: u32,
        redirect_id: u32,
        accept: u8,
    },
    // The player's answer to its open offer: 1 takes it, 0 turns it down.
    OfferResponse {
        event_id: u32,
        offer_id: u32,
        accept: u8,
    },
    // Death report with the victim's own death pose (`weapon` = means of death, `anim_group`/`anim`), so remotes replay
    // the exact animation. Commits the death and triggers `PlayerWasted` (ADR 0017).
    DeathReport {
        event_id: u32,
        weapon: u8,
        anim_group: u16,
        anim: u16,
    },
    // The client's view `view_id` loaded its page (`VIEW_STATUS_READY`) or failed for the given reason.
    ViewStatus {
        event_id: u32,
        view_id: u32,
        status: u8,
    },
    // An action of the open view: `count` tagged fields, then only padding. `revision` is that of the last snapshot the
    // page got.
    ViewAction {
        event_id: u32,
        view_id: u32,
        revision: u32,
        action: [u8; VIEW_NAME_LEN],
        count: u8,
        fields: [u8; VIEW_FIELDS_LEN],
    },
    // The signed identity an auth site gave the view of a connection in PreAuth (ADR 0055): `len` bytes of a compact JWT,
    // then only padding. Only the core reads it.
    AuthAssertion {
        event_id: u32,
        len: u16,
        jwt: [u8; AUTH_ASSERTION_LEN],
    },
    // The waypoint the player has on its map now: set at `pos` (x, y) or, with `active` 0, none.
    PlayerWaypoint {
        event_id: u32,
        active: u8,
        pos: [f32; 2],
    },
    // Its client applied the sea level of the `WaterLevel` with event id `level_event`, and none it was sent after.
    WaterApplied {
        event_id: u32,
        level_event: u32,
    },
    // The answer to the `ServerKeepalive` carrying `nonce`. Unreliable.
    ClientPong {
        nonce: u32,
    },
}

/// A packet the server sends to a client. `RemotePlayerSync`/`PlayerLeave` carry the subject's
/// `player_token` (its generation) so a reused `player_id` is not confused with the previous owner.
#[derive(Debug, Clone, PartialEq)]
pub enum Outbound {
    // Tells every connection the server is alive: a player with no events would otherwise hear nothing. Unreliable. The
    // client answers `nonce` with `ClientPong`; `rtt_ms` is the connection's round trip, `KEEPALIVE_NO_RTT` before the
    // first sample.
    ServerKeepalive {
        nonce: u32,
        rtt_ms: u16,
    },
    // Handshake reply in a hello frame: session accept (`version`/`id`, the control channel's secret `token`, the
    // public `player_token`), world baseline (time, weather; ADR 0010), the drive-by
    // intervals and the garage doors (`DriveByIntervals` / `GarageDoors` carry a later change). No spawn info or money:
    // the player materializes on `SpawnPlayer` (ADR 0022).
    ServerHello {
        version: u16,
        id: u32,
        token: u64,
        player_token: u32,
        time_hours: u8,
        time_minutes: u8,
        weather: u8,
        driveby_intervals: [u16; DRIVEBY_WEAPON_COUNT],
        garage_doors: u64,
        // The TCP port of the client files on the game's address, never 0.
        client_files_port: u16,
        // The TCP port of the secure control channel on the game's address, never 0.
        control_port: u16,
        // The connection waits in PreAuth for the auth resource (`AuthAccepted` lets it in); false: it joined.
        auth_pending: bool,
        // The server relays voice chat: the connection sends and receives voice frames once it joined.
        voice: bool,
    },
    // The answer to a repeated `ClientHello` whose join waits for its turn, in a hello frame: at most `ahead` joins are
    // let in before it.
    JoinQueued {
        ahead: u16,
    },
    // The frame of a player shown to the recipient, without the owner's echoes.
    RemotePlayerSync {
        id: u32,
        player_token: u32,
        seq: u32,
        frame: Frame,
    },
    // The server-set traits of a player shown to the recipient and its relation to the recipient, on the reliable event
    // lane: a show and every change send it.
    PlayerTraits {
        id: u32,
        player_token: u32,
        event_id: u32,
        traits: PlayerTraits,
        relation: Relation,
    },
    PlayerLeave {
        id: u32,
        player_token: u32,
    },
    // The player left the recipient's world scope: remove its puppet but keep the generation. `last_seq` is the last frame
    // relayed to this recipient, so a straggler cannot bring the puppet back; a newer frame shows it again.
    PlayerStreamOut {
        id: u32,
        player_token: u32,
        event_id: u32,
        last_seq: u32,
        // The last shot of the period it was shown in: what was fired before the next show (docs/protocol/README.md).
        last_shot_order: u32,
    },
    // Chat line on the S->C reliable lane; resent until acked.
    ChatMessage {
        id: u32,
        event_id: u32,
        name: [u8; NAME_LEN],
        color: u32, // 0xRRGGBB or PLAYER_COLOR_DEFAULT
        text: Box<[u8; CHAT_LEN]>,
    },
    // Cumulative ack of the client's C->S stream.
    ServerAck {
        ack: u32,
    },
    // Relayed shot ray: the sender's id/generation + the captured ray. Receivers replay it natively.
    RemoteWeaponShot {
        id: u32,
        player_token: u32,
        order: u32,
        weapon: u32,
        start: [f32; 3],
        end: [f32; 3],
        // The weapon properties revision of the accepted shot: receivers replay it by that table.
        props_rev: u16,
        relation: Relation,
        rewind: Option<ShotRewind>,
    },
    // Relayed vehicle volley: the shooter's id/generation, its vehicle and rays. Receivers fire the native weapon of
    // their copy of that vehicle along the rays.
    RemoteVehicleShot {
        id: u32,
        player_token: u32,
        order: u32,
        vehicle_id: u32,
        count: u8,
        rays: [Ray; MAX_VEHICLE_SHOT_RAYS],
        // As `RemoteWeaponShot`; the sender's echo, unchecked for the cannon, which reads no weapon properties.
        props_rev: u16,
        relation: Relation,
        rewind: Option<ShotRewind>,
    },
    // Relayed projectile on the S->C reliable lane: receivers spawn it with creator = the sender's puppet and replay
    // `velocity` verbatim. No damage on the wire.
    RemoteProjectileCreate {
        id: u32,
        player_token: u32,
        event_id: u32,
        weapon: u32,
        origin: [f32; 3],
        velocity: [f32; 3],
        forward: [f32; 3], // rocket aim orientation (see Inbound::ProjectileCreate::forward)
        // The vehicle (id, life) that launched it, else the sender on foot; the accepted lock (id, life).
        launcher: Option<(u32, u8)>,
        target: Option<(u32, u8)>,
        relation: Relation,
    },
    // Relayed detonation: receivers detonate that sender's own satchels.
    RemoteSatchelDetonate {
        id: u32,
        player_token: u32,
        event_id: u32,
        relation: Relation,
    },
    // Accepted stealth kill, broadcast to everyone INCLUDING both parties: each resolves both ids against itself and
    // plays the pair. The only authorization for the presentation; the death follows on the normal death events.
    RemoteStealthKill {
        attacker_id: u32,
        attacker_token: u32,
        victim_id: u32,
        victim_token: u32,
        event_id: u32,
    },
    // Respawn grant at `spawn`/`heading` in interior `area` (ADR 0017). `life` is the life it starts, the same on a
    // repeated grant, so the client never applies a grant of a life it already started.
    RespawnPlayer {
        spawn: [f32; 3],
        heading: f32,
        area: i32,
        life: u16,
    },
    // Connect-spawn grant with the gamemode-armed spawn info (`spawn`/`heading`/`skin`/`variant`, ADR 0022/0023). Skin
    // rides the connect spawn only.
    SpawnPlayer {
        spawn: [f32; 3],
        heading: f32,
        area: i32,
        skin: u32,
        variant: u16,
    },
    // Weapon-skill snapshot of one player (0..1000 each); slow state, not on `Frame`.
    PlayerSkills {
        id: u32,
        player_token: u32,
        event_id: u32,
        skills: [u16; WEAPON_SKILL_COUNT],
    },
    // Wanted level 0..6 of the recipient's own player (recipient-implicit).
    SetWanted {
        event_id: u32,
        level: u8,
    },
    // Pickup show (`active`=1: model, pos, scale (1.0 = stock), highlight, pose revision) or hide (`active`=0). A show
    // of a pickup shown already replaces it. Native pickup type and rewards are not on the wire.
    PickupSync {
        event_id: u32,
        pickup_id: u32,
        active: bool,
        model: u32,
        pos: [f32; 3],
        scale: f32,
        highlight: bool,
        rev: u32,
    },
    // Vehicle show (`active`=1: model, pos, heading in degrees, two colors, health, wrecked, epoch, damage, params, open
    // doors, relay serial) or hide. Who receives it: distance + world scope.
    VehicleSync {
        event_id: u32,
        vehicle_id: u32,
        active: bool,
        model: u16,
        pos: [f32; 3],
        // `pos` is the vehicle's origin as play left it, not its spawn point (where the bottom of its collision goes).
        moved: bool,
        heading: f32,
        colors: [u8; 2],
        health: f32,
        wrecked: bool,
        // The wreck sank (shown as it is, not burnt out).
        drowned: bool,
        epoch: u8,
        damage: VehicleDamageStatus,
        // `VEHICLE_PARAM_*` bits and the open doors (bit mask).
        params: u16,
        doors: u8,
        // The vehicle's relay serial when the show was built: no `RemoteVehicleFrame` up to it is newer than the show.
        relay_seq: u32,
        // The revisions of the gamemode's health and damage sets the shown state includes.
        health_rev: u16,
        damage_rev: u16,
        // The vehicle towing it, if it is hitched.
        tractor: Option<u32>,
        // The helicopter whose winch carries it, if any.
        lifter: Option<u32>,
        // A train: it faces along its track, it is off its rails (false for other vehicles), the game may derail it
        // (true for other vehicles).
        train_clockwise: bool,
        train_derailed: bool,
        train_derailable: bool,
        // Its moving part, landing gear and turret as of `relay_seq` (`VehicleState.part`, `gear`, `turret_yaw` and
        // `turret_pitch`).
        part: u16,
        gear: u8,
        turret: [f32; 2],
        // The revision of the gamemode's last siren switch (`VehicleState.siren_rev`).
        siren_rev: u16,
        // The revision of the gamemode's last transform (`VehicleState.pose_rev`).
        pose_rev: u16,
        // The revisions of the gamemode's last landing gear, turret and moving part commands (`VehicleMovingParts`).
        gear_rev: u16,
        turret_rev: u16,
        part_rev: u16,
        // The extras it shows (`VEHICLE_NO_EXTRA` on the wire for none).
        variant: [Option<u8>; 2],
        // Its dirt level, 0..=`MAX_VEHICLE_DIRT`.
        dirt: u8,
    },
    // A seat change of `player_id` (generation `player_token`) in `vehicle_id`, on the reliable
    // event lane. `kind` is one of the `OCCUPANCY_*` constants; `seat` 0 = driver, `1..` = passenger.
    VehicleOccupancy {
        event_id: u32,
        vehicle_id: u32,
        player_id: u32,
        player_token: u32,
        seat: u8,
        kind: u8,
    },
    // Relayed `VehicleFrame`, unreliable, to everyone it is streamed to except its source (driver or syncer,
    // generation-guarded); `seq` = the vehicle's relay serial (wrapping serial order across controllers).
    RemoteVehicleFrame {
        source_id: u32,
        source_token: u32,
        seq: u32,
        vehicle_id: u32,
        state: VehicleState,
    },
    // The recipient starts (`active`) or stops syncing `vehicle_id`, a vehicle without a driver,
    // on the reliable event lane. While it syncs, it sends that vehicle's `VehicleFrame`s.
    VehicleSyncer {
        event_id: u32,
        vehicle_id: u32,
        active: bool,
    },
    // Vehicle death, to everyone it is streamed to: an explosion blows up copies unless already wrecked; a drowned one
    // is left as is.
    VehicleDeath {
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        cause: u8,
        killer: Option<(u32, u32)>,
    },
    // Damage status from the controlling player (to everyone else) or the gamemode (to everyone, controller too), with
    // the revision of the gamemode's last damage set (bumped by a gamemode set only).
    RemoteVehicleDamage {
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        status: VehicleDamageStatus,
        damage_rev: u16,
    },
    // The gamemode set the health of `vehicle_id` (life `epoch`), on the reliable event lane, to
    // everyone it is streamed to: every copy takes it, and its controller echoes `health_rev` from then on.
    VehicleHealth {
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        health: f32,
        health_rev: u16,
    },
    // The tow link of `trailer_id` now: hitched to `tractor`, or free (`None`). `place` = the gamemode hitched it, so every
    // copy is put at the tractor's tow bar.
    VehicleTrailer {
        event_id: u32,
        trailer_id: u32,
        tractor: Option<u32>,
        place: bool,
    },
    // What carries `vehicle_id` now: the winch of `heli`, or nothing (`None`).
    VehicleLift {
        event_id: u32,
        vehicle_id: u32,
        heli: Option<u32>,
    },
    // The server's direction, derail and derail protection of train `vehicle_id`, to everyone it is streamed to;
    // `speed` (along the track, units per step) = the gamemode set it, every copy takes it once.
    TrainState {
        event_id: u32,
        vehicle_id: u32,
        clockwise: bool,
        derailed: bool,
        derailable: bool,
        speed: Option<f32>,
    },
    // The vehicle the recipient drives remotely now (an RC; `None` = none any more), with whether the fire key blows it
    // up, on the reliable event lane. The recipient also syncs it (`VehicleSyncer`).
    VehicleRemote {
        event_id: u32,
        vehicle_id: Option<u32>,
        detonation: bool,
    },
    // Vehicle params (`VEHICLE_PARAM_*`) and open doors, whole state; only `doors_set` were just moved. `siren_rev` is the
    // revision of the gamemode's last siren switch, which the driver's copy echoes in its frames.
    VehicleParams {
        event_id: u32,
        vehicle_id: u32,
        params: u16,
        doors: u8,
        doors_set: u8,
        siren_rev: u16,
    },
    // The landing gear (`VehicleState.gear`), turret (yaw, pitch) and moving part the server holds, whole state, with the
    // revision of the gamemode's last command to each; a copy takes a command once and its controller echoes the
    // revisions in its frames. `relay_seq` is the vehicle's relay serial when it was built: no `RemoteVehicleFrame` up
    // to it is newer.
    VehicleMovingParts {
        event_id: u32,
        vehicle_id: u32,
        relay_seq: u32,
        gear: u8,
        turret: [f32; 2],
        part: u16,
        gear_rev: u16,
        turret_rev: u16,
        part_rev: u16,
    },
    // The answer to a `ClientHello` that got no slot, as the reason of the connection's close. `text` is the gamemode's or
    // the ban's NUL-padded UTF-8 reason, zeros otherwise; `ban_seconds` the seconds a ban has left, 0 for a permanent ban
    // and every other reason.
    ConnectReject {
        reason: ConnectRefusal,
        text: [u8; CONNECT_REJECT_TEXT_LEN],
        ban_seconds: u32,
    },
    // The auth resource let the connection in: the first event of its reliable lane, before its join.
    AuthAccepted {
        event_id: u32,
    },
    // The kick notice, as the reason of the connection's close; `reason` NUL-padded UTF-8. Others see `PlayerLeave`.
    KickNotify {
        reason: [u8; KICK_REASON_LEN],
    },
    // A move to another server for the player to agree to (ADR 0125); an empty `host` is the address the player joined
    // by, an empty `password` none. Both NUL-padded.
    RedirectOffer {
        event_id: u32,
        redirect_id: u32,
        host: Box<[u8; REDIRECT_HOST_LEN]>,
        port: u16,
        password: [u8; MAX_PASSWORD_BYTES],
    },
    // Teleport of the recipient's own player (`pos`, `heading` degrees, `area`); the catalog stays server-side.
    // With `ground` the client ignores `pos` z and stands the player on the ground under x, y; with `camera_behind` its
    // camera starts behind the player instead of keeping its direction.
    TeleportPlayer {
        event_id: u32,
        pos: [f32; 3],
        heading: f32,
        area: i32,
        ground: bool,
        camera_behind: bool,
    },
    // Weapon grant to the recipient's own player. `set_as_current` equips it (never the parachute); others see the
    // held weapon via `Frame`. Facade-validated id and ammo. `rev` = inventory revision after this mutation (ADR 0024),
    // echoed in `Frame.weapon_rev` once applied.
    GiveWeapon {
        event_id: u32,
        weapon_type: u32,
        ammo: u32,
        set_as_current: bool,
        rev: u16,
    },
    // Additive health: add `amount`, clamp to `max` client-side, never lower (ADR 0014). `rev`: the vital revision
    // (`Frame::vital_rev`).
    GiveHealth {
        event_id: u32,
        amount: f32,
        max: f32,
        rev: u16,
    },
    // Additive armor reward — identical shape/semantics to `GiveHealth`, applied to the recipient's
    // own armor.
    GiveArmor {
        event_id: u32,
        amount: f32,
        max: f32,
        rev: u16,
    },
    // Server system line to one player (command replies, notices).
    ServerMessage {
        event_id: u32,
        text: Box<[u8; CHAT_LEN]>,
        segment_count: u8,
        segments: [ChatSegment; CHAT_SEGMENTS],
    },
    // The look of the built-in UI, on connect and on every change.
    UiTheme {
        event_id: u32,
        theme: UiTheme,
    },
    // Whether the game mode lets the player transmit voice, and how strongly voices behind obstacles are muffled; on
    // joining and on every change.
    VoicePolicy {
        event_id: u32,
        may_transmit: bool,
        // 0: off; otherwise the strength in percent, up to MAX_VOICE_OCCLUSION.
        occlusion: u8,
    },
    // The voice channels the player is a member of now, in id order; on every change.
    VoiceChannels {
        event_id: u32,
        channels: Vec<VoiceChannel>,
    },
    // The default keys of the platform actions (engine, lights, passenger); 0 = the action is off.
    PlatformKeys {
        event_id: u32,
        keys: [u8; PLATFORM_ACTIONS],
    },
    // A script action a resource declared; the player picks its key, `default_key` 0 = none.
    ActionDeclare {
        event_id: u32,
        action_id: u32,
        default_key: u8,
        default_mods: u8,
        name: [u8; ACTION_NAME_LEN],
        description: [u8; ACTION_DESCRIPTION_LEN],
    },
    ActionRemove {
        event_id: u32,
        action_id: u32,
    },
    // A 3D text label shown to this player (`active`=1, also on a change) or hidden (`active`=0: only the id counts).
    // `pos` is the offset from what it is attached to.
    Label3D {
        event_id: u32,
        label_id: u32,
        active: bool,
        color: u32,
        pos: [f32; 3],
        draw_distance: f32,
        attach_kind: u8,
        attach_id: u32,
        text: Box<[u8; LABEL_TEXT_LEN]>,
    },
    // A checkpoint of this player, same `active` contract.
    Checkpoint {
        event_id: u32,
        checkpoint_id: u32,
        active: bool,
        kind: u8,
        pos: [f32; 3],
        next: [f32; 3],
        radius: f32,
        color: u32,
    },
    // A world marker shown to this player, same `active` contract. A ring faces `target`.
    WorldMarker {
        event_id: u32,
        marker_id: u32,
        active: bool,
        kind: u8,
        pos: [f32; 3],
        size: f32,
        color: u32,
        alpha: u8,
        target: [f32; 3],
    },
    // A map blip shown to this player, same `active` contract. `pos` of an attached blip is where its entity last was.
    Blip {
        event_id: u32,
        blip_id: u32,
        active: bool,
        sprite: u8,
        color: u32,
        pos: [f32; 3],
        attach_kind: u8,
        attach_id: u32,
        size: f32,
        flags: u8,
    },
    // A gang zone shown to this player, same `active` contract. `flash_color` counts only while `flashing`; `rev` grows
    // with each change and an `EntityEdit` commit carries it.
    GangZone {
        event_id: u32,
        zone_id: u32,
        active: bool,
        flashing: bool,
        color: u32,
        alpha: u8,
        flash_color: u32,
        min: [f32; 2],
        max: [f32; 2],
        rev: u32,
    },
    // A removal of the game's buildings applied to this player, same `active` contract: `model` is a model id or
    // `BUILDING_ANY_MODEL`, the sphere as `building_removal_ok` reads it.
    BuildingRemoval {
        event_id: u32,
        removal_id: u32,
        active: bool,
        model: i32,
        pos: [f32; 3],
        radius: f32,
    },
    // The sea level of this player's world scope; None for the game's own.
    WaterLevel {
        event_id: u32,
        sea: Option<f32>,
    },
    // The gravity of this player's world scope (`gravity_ok`); `DEFAULT_GRAVITY` for the game's own.
    WorldGravity {
        event_id: u32,
        gravity: f32,
    },
    // The special properties on in this player's world scope (`WORLD_PROPERTY_*` bits); 0 for the game's own rules.
    WorldProperties {
        event_id: u32,
        properties: u8,
    },
    // The flight ceilings of this player's world scope (`ceilings_ok`), each None for the game's own.
    WorldCeilings {
        event_id: u32,
        ceilings: Ceilings,
    },
    // How fast the game runs in this player's world scope (`game_speed_ok`), `GAME_SPEED` for the game's own.
    WorldGameSpeed {
        event_id: u32,
        speed: f32,
    },
    // How the traffic lights of this player's world scope work, and how far the cycle is now (below `TRAFFIC_CYCLE_MS`).
    TrafficLights {
        event_id: u32,
        lights: TrafficLights,
        phase_ms: u16,
    },
    // Server-wide draw distances of object models: the first `count` entries of `MODEL_DRAW_DISTANCE_ENTRY_LEN` each
    // (model, meters or `GAME_DRAW_DISTANCE`) replace what the client had for those models. Sent on change and, while any
    // is set, after a connect in parts.
    ModelDrawDistances {
        event_id: u32,
        count: u8,
        entries: Box<[u8; MODEL_DRAW_DISTANCES_BODY_LEN]>,
    },
    // Server-wide hours of timed object models (ADR 0104): the first `count` entries of `MODEL_HOURS_ENTRY_LEN` each
    // (model, hour on, hour off, or both `GAME_MODEL_HOURS`) replace what the client had for those models. Sent on change
    // and, while any is set, after a connect in parts.
    ModelHours {
        event_id: u32,
        count: u8,
        entries: Box<[u8; MODEL_HOURS_BODY_LEN]>,
    },
    // Server-wide physical properties of game object models (ADR 0109): the first `count` entries of
    // `MODEL_PHYSICS_ENTRY_LEN` each (model, the bits of the properties set, a value for each) replace what the client
    // had for those models; no bits give a model the game's properties back. Sent on change and, while any is set, after
    // a connect in parts.
    ModelPhysics {
        event_id: u32,
        count: u8,
        entries: Box<[u8; MODEL_PHYSICS_BODY_LEN]>,
    },
    // Server-wide properties of the game's surfaces (ADR 0110): the first `count` entries of
    // `SURFACE_PROPERTIES_ENTRY_LEN` each (surface, the bits of the properties set, their values) replace what the client
    // had for those surfaces; no bits give a surface the game's properties back. Sent on change and, while any is set,
    // after a connect in parts.
    SurfaceProperties {
        event_id: u32,
        count: u8,
        entries: Box<[u8; SURFACE_PROPERTIES_BODY_LEN]>,
    },
    // The textures of vehicle, player, actor or object `id` (ADR 0087), its whole set: the first `count` entries of
    // `ENTITY_TEXTURE_ENTRY_LEN` each (image or screen number, target, slot, texture name) replace what the client had
    // for it. `player_token` is the player's connection generation, 0 for the other kinds.
    EntityTextures {
        event_id: u32,
        kind: u8,
        id: u32,
        player_token: u32,
        count: u8,
        entries: Box<[u8; ENTITY_TEXTURES_BODY_LEN]>,
    },
    // The effects of vehicle, player, actor or object `id` (ADR 0107), its whole set, as `EntityTextures` lays out its
    // textures: effect number, target and texture or material name each.
    EntityEffects {
        event_id: u32,
        kind: u8,
        id: u32,
        player_token: u32,
        count: u8,
        entries: Box<[u8; ENTITY_TEXTURES_BODY_LEN]>,
    },
    // The clips of the game that player or actor `id` plays a resource's clip in place of (ADR 0088), its whole set: the
    // first `count` entries of `ANIMATION_REPLACEMENT_ENTRY_LEN` each (game block, game clip, block number, clip index)
    // replace what the client had for it. `kind` is `ENTITY_PLAYER` or `ENTITY_ACTOR`; `player_token` the player's
    // connection generation, 0 for an actor.
    AnimationReplacements {
        event_id: u32,
        kind: u8,
        id: u32,
        player_token: u32,
        count: u8,
        entries: Box<[u8; ANIMATION_REPLACEMENTS_BODY_LEN]>,
    },
    // The form of a colshape shown to this player, same `active` contract: `a` and `b` as `colshape_shape_ok` reads them.
    // `rev` grows with each change and an `EntityEdit` commit carries it. A polygon's `points` in all go in parts: this
    // one holds `part` from index `first`.
    ColshapeShape {
        event_id: u32,
        colshape_id: u32,
        active: bool,
        form: u8,
        a: [f32; 3],
        b: [f32; 3],
        rev: u32,
        points: u16,
        first: u16,
        part: Vec<[f32; 2]>,
    },
    // Run `generation` of resource `name` has `files` client files; its manifest, served over HTTP, is `size` bytes with
    // this SHA-256. A newer generation replaces the manifest.
    ResourceFiles {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        files: u16,
        size: u32,
        sha256: [u8; CLIENT_FILE_HASH_LEN],
    },
    // Models `first..first + count` of the `total` of run `generation` of resource `name`: number, base model and model
    // file each, after the run's manifest; they go with the run's `ResourceRemove`.
    ResourceModels {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        total: u16,
        first: u16,
        count: u8,
        entries: Box<[u8; RESOURCE_MODELS_BODY_LEN]>,
    },
    // Textures `first..first + count` of the `total` of run `generation` of resource `name` (ADR 0082): game model, image
    // file and texture name each, after the run's models; they go with the run's `ResourceRemove`.
    ResourceTextures {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        total: u16,
        first: u16,
        count: u8,
        entries: Box<[u8; RESOURCE_TEXTURES_BODY_LEN]>,
    },
    // Which replacements and textures of run `generation` of resource `name` this player sees (ADR 0081): bit `i` of
    // `models` for the `i`th model of its `ResourceModels`, of `textures` for the `i`th of its `ResourceTextures`.
    // After the run's textures, and again whenever the set changes; the latest replaces the earlier.
    ResourceLooks {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        models: Box<[u8; RESOURCE_LOOKS_BITS_LEN]>,
        textures: Box<[u8; RESOURCE_LOOKS_BITS_LEN]>,
        // Bit `i`: the player sees effect `i` of the run's `ResourceEffects` on its game model (ADR 0107).
        effects: Box<[u8; RESOURCE_LOOKS_EFFECT_BITS_LEN]>,
    },
    // Effects `first..first + count` of the `total` of run `generation` of resource `name` (ADR 0107): effect number,
    // game model and texture, properties and values each, after the run's images; they go with the run's
    // `ResourceRemove`.
    ResourceEffects {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        total: u16,
        first: u16,
        count: u8,
        entries: Box<[u8; RESOURCE_EFFECTS_BODY_LEN]>,
    },
    // Effect `effect` draws `from` now and moves each value to `to` over what is left of that value's move (ADR 0107);
    // `moves` names the change that started each move, so a client already under way with one keeps its own progress.
    EffectValues {
        event_id: u32,
        effect: u16,
        from: EffectValues,
        to: EffectValues,
        duration_ms: [u32; EFFECT_VALUE_FIELDS],
        moves: [u32; EFFECT_VALUE_FIELDS],
    },
    // Clothing items `first..first + count` of the `total` of run `generation` of resource `name` (ADR 0086): item
    // number, slot and file each, after the run's textures; they go with the run's `ResourceRemove`.
    ResourceClothes {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        total: u16,
        first: u16,
        count: u8,
        entries: Box<[u8; RESOURCE_CLOTHES_BODY_LEN]>,
    },
    // Images `first..first + count` of the `total` of run `generation` of resource `name` (ADR 0087): image number and
    // file each, after the run's clothing items; they go with the run's `ResourceRemove`.
    ResourceImages {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        total: u16,
        first: u16,
        count: u16,
        entries: Box<[u8; RESOURCE_IMAGES_BODY_LEN]>,
    },
    // Screens `first..first + count` of the `total` of run `generation` of resource `name` (ADR 0108): screen number,
    // size, source and page each, after the run's manifest; they go with the run's `ResourceRemove`.
    ResourceScreens {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        total: u8,
        first: u8,
        count: u8,
        entries: Box<[u8; RESOURCE_SCREENS_BODY_LEN]>,
    },
    // Part `part` of `parts` of the JSON snapshot of `topic` for screen `screen`; `len` bytes of `data`, the rest zeros.
    ScreenData {
        event_id: u32,
        screen: u16,
        topic: [u8; VIEW_NAME_LEN],
        part: u8,
        parts: u8,
        len: u16,
        data: Box<[u8; VIEW_DATA_LEN]>,
    },
    // The HUD page `page` of run `generation` of resource `name` (ADR 0123) with its `flags` (HUD_FLAG_*), after the
    // run's manifest; it goes with the run's `ResourceRemove`.
    ResourceHud {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        page: [u8; CLIENT_PATH_LEN],
        flags: u8,
    },
    // Part `part` of `parts` of the JSON snapshot of `topic` for the HUD page of resource `name`; `len` bytes of
    // `data`, the rest zeros.
    HudData {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        topic: [u8; VIEW_NAME_LEN],
        part: u8,
        parts: u8,
        len: u16,
        data: Box<[u8; VIEW_DATA_LEN]>,
    },
    // The camera of screen `screen` (ADR 0108) while the recipient is in its world scope: at `pos`, looking at
    // `look_at`, `fov` degrees wide. `active` false: the recipient has none for the screen, the rest zeros.
    ScreenCamera {
        event_id: u32,
        screen: u16,
        active: bool,
        pos: [f32; 3],
        look_at: [f32; 3],
        fov: f32,
    },
    // The animation blocks of run `generation` of resource `name` (ADR 0088): `count` entries of block number, file and
    // block name, after the run's images; they go with the run's `ResourceRemove`.
    ResourceAnimations {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        count: u8,
        entries: Box<[u8; RESOURCE_ANIMATIONS_BODY_LEN]>,
    },
    // Run `generation` of resource `name` stopped: its manifest and view are gone.
    ResourceRemove {
        event_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
    },
    // Opens the player's view on page `entry` of run `generation` of resource `name`, replacing the open view; with
    // `VIEW_FLAG_HUD` the view is the run's HUD page, which takes the input (ADR 0123), drawn where a view is with
    // `VIEW_FLAG_VIEW_LAYER`. `origins` (ADR 0055) are the auth
    // sites it may `fetch` while the connection waits in PreAuth; empty otherwise.
    ViewOpen {
        event_id: u32,
        view_id: u32,
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        entry: [u8; CLIENT_PATH_LEN],
        input: u8,
        flags: u8,
        origins: Box<[u8; VIEW_ORIGINS_LEN]>,
    },
    ViewClose {
        event_id: u32,
        view_id: u32,
    },
    // Part `part` of `parts` of the JSON snapshot of `topic` at `revision`; `len` bytes of `data`, the rest zeros.
    ViewData {
        event_id: u32,
        view_id: u32,
        revision: u32,
        topic: [u8; VIEW_NAME_LEN],
        part: u8,
        parts: u8,
        len: u16,
        data: Box<[u8; VIEW_DATA_LEN]>,
    },
    // The waypoint the server puts on the recipient's map at `pos` (x, y); `active` false takes it off.
    SetWaypoint {
        event_id: u32,
        active: bool,
        pos: [f32; 2],
    },
    // An object shown, changed or hidden. `pos` and `rot` are the pose now, relative to the parent when attached; a
    // `move_ms` above 0 is the time left to reach `to` and `rot_to`.
    ObjectState {
        event_id: u32,
        object_id: u32,
        active: bool,
        model: u16,
        pos: [f32; 3],
        rot: [f32; 3],
        interior: i32,
        attach_kind: u8,
        attach_id: u32,
        move_ms: u32,
        to: [f32; 3],
        rot_to: [f32; 3],
        rev: u32, // `EntityEdit.rev` echoes it
        bone: u8, // 0 = the root; with a player parent only
        broken: bool,
        collision: bool, // false: players, vehicles and shots pass through it
        scale: f32,      // times the model's size
        // Changes when the gamemode places or moves the object anew, not when it is shown again as it goes.
        pose_rev: u32,
        materials: Vec<ObjectMaterial>, // by ascending slot; empty when hidden
    },
    // A static actor shown, changed or hidden. `model` and `variant` are a skin as in `SetSkin`; `heading` is in
    // degrees. An empty `lib` is no animation; `anim_rev` changes when the animation is set or cleared, and `elapsed_ms`
    // is how long it has played by now. `aim_player_token` is the generation of `aim_player`; `on_ground` stands the
    // actor on the surface under `pos`; `combat` holds the `ACTOR_VULNERABLE` / `ACTOR_DEAD` / `ACTOR_FIRING` bits.
    ActorState {
        event_id: u32,
        actor_id: u32,
        active: bool,
        model: u32,
        variant: u16,
        pos: [f32; 3],
        heading: f32,
        rev: u32,
        anim_rev: u32,
        lib: [u8; ANIM_NAME_LEN],
        name: [u8; ANIM_NAME_LEN],
        delta: f32,
        flags: u8,
        time: u32,
        elapsed_ms: u32,
        weapon: u8,
        aim: u8,
        aim_pos: [f32; 3],
        aim_player: u32,
        aim_player_token: u32,
        vehicle_id: u32, // 0 = in no vehicle
        seat: u8,
        on_ground: bool,
        clothes: [u16; CLOTHING_SLOTS], // `outfit_ok`; worn while `model` is 0
        combat: u8,
    },
    // A preset visual effect shown or hidden. `effect` is a preset id; `pos` is the offset from the entity when attached;
    // `remaining_ms` is how long it plays from now, 0 until hidden.
    EffectState {
        event_id: u32,
        effect_id: u32,
        active: bool,
        effect: u8,
        pos: [f32; 3],
        attach_kind: u8,
        attach_id: u32,
        remaining_ms: u32,
    },
    // A world weapon shown, changed or hidden: a weapon that stands at `pos` on its own, aims at `aim` and fires while
    // `firing`, and fires `shots - held shots` single shots when `shots` grows.
    WorldWeaponState {
        event_id: u32,
        weapon_id: u32,
        active: bool,
        weapon: u8,
        pos: [f32; 3],
        rot: [f32; 3],
        interior: u8,
        rev: u32,
        aim: WorldWeaponAim,
        firing: bool,
        shots: u32,
        interval_ms: u16,
    },
    // An edit session opened, changed or closed. Sent on any change of these fields.
    EditState {
        event_id: u32,
        active: bool,
        grid: f32,
        angle: f32,
        pick: bool,
        selected_kind: u8,
        selected: u32, // entity id of `selected_kind`, 0 = none
        // Where the session's camera starts, position and view direction: only on the state that opens it.
        camera: Option<([f32; 3], [f32; 3])>,
    },
    // The recipient's Studio opened, changed or closed (docs/protocol/editor.md §The Studio).
    StudioState {
        event_id: u32,
        state: Box<StudioState>,
    },
    // A part of a page of its scene list.
    StudioRows {
        event_id: u32,
        rows: Box<StudioRowsPart>,
    },
    // A part of its inspector's form.
    StudioForm {
        event_id: u32,
        form: Box<StudioFormPart>,
    },
    // The resource's answer to a Studio action.
    StudioAnswer {
        event_id: u32,
        key: String,
        ok: bool,
        text: String,
    },
    // Items of the menu level `menu_id`, from `first_item`; the client holds them until `MenuShow` of that level.
    MenuItems {
        event_id: u32,
        menu_id: u32,
        first_item: u16,
        item_count: u8,
        body: Box<[u8; TABLE_ROWS_BODY_LEN]>,
    },
    // Puts a menu level on the screen, replacing the one there. `nested`: a step back returns to a parent level.
    MenuShow {
        event_id: u32,
        menu_id: u32,
        items: u16,
        selected: u16,
        nested: bool,
        title: [u8; DIALOG_TITLE_LEN],
    },
    MenuHide {
        event_id: u32,
        menu_id: u32,
    },
    // A card with an answer in `remaining_ms`, no input capture. The server keeps the time; the client's clock only draws it.
    OfferShow {
        event_id: u32,
        offer_id: u32,
        remaining_ms: u32,
        title: [u8; DIALOG_TITLE_LEN],
        text: Box<[u8; OFFER_TEXT_LEN]>,
        accept: [u8; DIALOG_BUTTON_LEN],
        decline: [u8; DIALOG_BUTTON_LEN],
    },
    OfferHide {
        event_id: u32,
        offer_id: u32,
    },
    // A marker shown to this player, same `active` contract as a blip. `pos` of an attached one is where its entity last was.
    ObjectiveMarker {
        event_id: u32,
        marker_id: u32,
        active: bool,
        icon: u8,
        color: u32,
        pos: [f32; 3],
        attach_kind: u8,
        attach_id: u32,
        text: [u8; MARKER_TEXT_LEN],
    },
    // One gauge of the block, slots in drawing order. `value` is in steps of `HUD_PROGRESS_FULL`.
    HudGauge {
        event_id: u32,
        slot: u8,
        active: bool,
        icon: u8,
        value: u16,
        color: u32,
        label: [u8; HUD_GAUGE_LABEL_LEN],
    },
    // The mode's fields of the speedometer, replacing the last ones.
    HudSpeedometer {
        event_id: u32,
        fuel: u16,
        lock: u8,
    },
    // The components of the game's own HUD hidden for this player, replacing the last set.
    GameHud {
        event_id: u32,
        hidden: u16,
    },
    // Opens a modal dialog, replacing the open one. A list's items are the lines of `body`; an empty `button2` = none.
    DialogShow {
        event_id: u32,
        dialog_id: u32,
        kind: u8,
        title: [u8; DIALOG_TITLE_LEN],
        button1: [u8; DIALOG_BUTTON_LEN],
        button2: [u8; DIALOG_BUTTON_LEN],
        body: Box<[u8; DIALOG_BODY_LEN]>,
    },
    // Opens a form as the modal dialog, replacing the open one. `body` holds `count` encoded fields, then only padding.
    DialogForm {
        event_id: u32,
        dialog_id: u32,
        count: u8,
        title: [u8; DIALOG_TITLE_LEN],
        button1: [u8; DIALOG_BUTTON_LEN],
        button2: [u8; DIALOG_BUTTON_LEN],
        body: Box<[u8; DIALOG_BODY_LEN]>,
    },
    // Closes dialog `dialog_id` if it is still open: a modal one or a passive table.
    DialogHide {
        event_id: u32,
        dialog_id: u32,
    },
    // Rows of version `rev` of table `dialog_id`, from `first_row`; the client holds them until `DialogTable` of that version.
    DialogTableRows {
        event_id: u32,
        dialog_id: u32,
        rev: u32,
        first_row: u16,
        row_count: u8,
        columns: u8,
        body: Box<[u8; TABLE_ROWS_BODY_LEN]>,
    },
    // Puts version `rev` of table `dialog_id` on the screen, after its rows. `passive`: no buttons, answer or input.
    DialogTable {
        event_id: u32,
        dialog_id: u32,
        rev: u32,
        passive: bool,
        columns: u8,
        rows: u16,
        title: [u8; DIALOG_TITLE_LEN],
        button1: [u8; DIALOG_BUTTON_LEN],
        button2: [u8; DIALOG_BUTTON_LEN],
        align: [u8; MAX_TABLE_COLUMNS],
        column_titles: Box<[[u8; TABLE_COLUMN_TITLE_LEN]; MAX_TABLE_COLUMNS]>,
    },
    // The centered title and subtitle, replacing the last; `active = false` takes it down and carries nothing else.
    HudAnnouncement {
        event_id: u32,
        active: bool,
        remaining_ms: u32,
        color: u32,
        title: [u8; HUD_ANNOUNCEMENT_TITLE_LEN],
        subtitle: [u8; HUD_ANNOUNCEMENT_SUBTITLE_LEN],
    },
    // The countdown; `total_ms` is what the remaining line is a share of. The client counts by itself, zero is no event.
    HudCountdown {
        event_id: u32,
        active: bool,
        remaining_ms: u32,
        total_ms: u32,
        label: [u8; HUD_COUNTDOWN_LABEL_LEN],
    },
    HudStatusLine {
        event_id: u32,
        slot: u8,
        active: bool,
        color: u32, // of the value
        label: [u8; HUD_STATUS_LABEL_LEN],
        text: [u8; HUD_STATUS_TEXT_LEN],
    },
    // A kill feed row, already `age_ms` old; an empty `killer` = none. Any `cause` passes: the client draws the unknown.
    HudKillFeedAdd {
        event_id: u32,
        age_ms: u32,
        killer: [u8; NAME_LEN],
        victim: [u8; NAME_LEN],
        cause: u8,
        killer_color: u32, // 0xRRGGBB or PLAYER_COLOR_DEFAULT
        victim_color: u32, // same
    },
    HudKillFeedClear {
        event_id: u32,
    },
    HudProgress {
        event_id: u32,
        active: bool,
        from: u16,
        to: u16,
        remaining_ms: u32,
        color: u32,
        label: [u8; HUD_PROGRESS_LABEL_LEN],
    },
    HudNotificationAdd {
        event_id: u32,
        age_ms: u32,
        duration_ms: u32,
        color: u32,
        text: [u8; HUD_NOTIFICATION_TEXT_LEN],
    },
    HudNotificationClear {
        event_id: u32,
    },
    ActionPrompt {
        event_id: u32,
        active: bool,
        action_id: u32,
        text: [u8; ACTION_PROMPT_TEXT_LEN],
    },
    // Death broadcast with the victim's pose: the actuation edge for every OTHER client (ADR 0017); life state still
    // rides `Frame.alive` for late joiners.
    PlayerWasted {
        id: u32,
        player_token: u32,
        event_id: u32,
        weapon: u8,
        anim_group: u16,
        anim: u16,
    },
    // Respawn broadcast: other clients recreate that player's puppet at `spawn`/`heading` (ADR 0017). The respawning
    // player itself gets `RespawnPlayer`.
    PlayerSpawned {
        id: u32,
        player_token: u32,
        event_id: u32,
        spawn: [f32; 3],
        heading: f32,
        // The subject's last accepted PlayerSync seq at the grant: relayed frames up to it belong to the dead life.
        sync_seq: u32,
    },
    // Absolute health SET on the recipient's own player: clamp(value, 0, MAX_VITAL_SET), lowering allowed; 0 kills; a set
    // while dead is dropped client-side (ADR 0045). `rev`: the vital revision (`Frame::vital_rev`).
    SetHealth {
        event_id: u32,
        value: f32,
        rev: u16,
    },
    // Absolute armor SET — identical shape/semantics to `SetHealth`, applied to the recipient's own armor.
    SetArmor {
        event_id: u32,
        value: f32,
        rev: u16,
    },
    // Appearance of the recipient's own player `{model, variant}`; `variant` is an opaque non-zero id.
    SetSkin {
        event_id: u32,
        model: u32,
        variant: u16,
    },
    // Per-player time-of-day (0..=23, 0..=59); the client holds it. The server keeps no per-player value.
    SetTime {
        event_id: u32,
        hours: u8,
        minutes: u8,
    },
    // Per-player weather (0..=MAX_WEATHER, rejected before relay).
    SetWeather {
        event_id: u32,
        weather: u8,
    },
    // Global running clock: the client free-runs at `minute_ms` per game-minute from `hours`:`minutes`. Sent on
    // connect, on mode/rate change and periodically; the client snaps on large drift and nudges the rate for small drift.
    // `SetTime` is the frozen counterpart.
    RunClock {
        event_id: u32,
        hours: u8,
        minutes: u8,
        minute_ms: u32,
    },
    // Server-wide drive-by fire interval of each drive-by weapon (ms or `DRIVEBY_ON_FOOT`, `DRIVEBY_FIRST_WEAPON` first).
    // `ServerHello` carries it on connect, this packet on change.
    DriveByIntervals {
        event_id: u32,
        intervals: [u16; DRIVEBY_WEAPON_COUNT],
    },
    // Server-wide multiplier of the damage a player takes from each class of `DAMAGE_MULTIPLIER_WEAPONS`, in that order
    // (`GAME_DAMAGE_MULTIPLIER` = the game's own). Sent on change, and after `ServerHello` while any is set: a fresh
    // connection starts at the game's own.
    DamageMultipliers {
        event_id: u32,
        multipliers: [f32; DAMAGE_MULTIPLIER_COUNT],
    },
    // Server-wide weapon glitches the gamemode allows (`GLITCH_*` bits). Sent on change, and after `ServerHello` while any
    // is allowed: a fresh connection forbids them all.
    WeaponGlitches {
        event_id: u32,
        allowed: u8,
    },
    // Reload the hitscan weapon the recipient's own player holds; no-op when it holds another, its clip is full or
    // it has nothing to load.
    ReloadWeapon {
        event_id: u32,
        weapon_type: u32,
    },
    // Server-wide open garage doors: bit `id` set = garage `id` open (`GARAGE_COUNT` bits). `ServerHello` carries it on
    // connect, this packet on change.
    GarageDoors {
        event_id: u32,
        open: u64,
    },
    // A vehicle's whole tuning: its part of each kind (index = kind, 0 = none), paintjob (`TUNING_UNSET` = plain
    // colors), plate (all zero = the game's own), `VEHICLE_TUNING_*` flags (the taxi light, the nitro mode) and nitro charges (0 without nitro). Sent
    // after a show of a tuned vehicle and on every change.
    VehicleTuning {
        event_id: u32,
        vehicle_id: u32,
        components: [u16; VEHICLE_COMPONENT_SLOTS],
        paintjob: u8,
        plate: [u8; VEHICLE_PLATE_LEN],
        flags: u8,
        nitro: u8,
    },
    // The handling properties the gamemode set on a vehicle: bit `i` of `mask` = property `i` (wire order in
    // `vehicle_handling::PROPERTIES`) is set to `values[i]` (HANDLING.CFG units); the rest are the model's own (0 on the
    // wire). Sent after a show of a vehicle with any set and on every change.
    VehicleHandling {
        event_id: u32,
        vehicle_id: u32,
        mask: u32,
        values: [f32; HANDLING_PROPERTIES],
    },
    // The gamemode moved `vehicle_id` (life `epoch`), to everyone it is streamed to: the fields `flags` names
    // (`VEHICLE_TRANSFORM_*`; the others are 0) go on every copy, speeds in units per physics step, and a frozen
    // vehicle is held still at `pos` / `rot`, or at the copy's own position and rotation for a field it does not carry.
    // `relay_seq` is the vehicle's relay serial when it was built: no `RemoteVehicleFrame` up to it is newer. Its
    // controller echoes `pose_rev` from then on. A train takes only its place on its track: `rail` (meters from the
    // track start) on `track`, at rest. Those aboard also get `interior` when the server moves the vehicle to another
    // one with them. Also sent after a show of a frozen vehicle or of a train whose place the server
    // knows.
    VehicleTransform {
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        relay_seq: u32,
        pose_rev: u16,
        flags: u8,
        pos: [f32; 3],
        rot: [f32; 4],
        move_speed: [f32; 3],
        turn_speed: [f32; 3],
        rail: f32,
        track: u8,
        interior: i32,
    },
    // The gamemode painted `vehicle_id` with `colors` (primary, secondary; 0..=`VEHICLE_MAX_COLOR`), to everyone it is
    // streamed to.
    VehicleColors {
        event_id: u32,
        vehicle_id: u32,
        colors: [u8; 2],
    },
    // The gamemode set the dirt level of `vehicle_id` (0..=`MAX_VEHICLE_DIRT`), to everyone it is streamed to.
    VehicleDirt {
        event_id: u32,
        vehicle_id: u32,
        dirt: u8,
    },
    // The gravity `vehicle_id` falls by (`gravity_vector_ok`), pointing where it pulls, None for its world's (ADR 0143). To
    // everyone it is streamed to, on a change and after the show of one that has its own.
    VehicleGravity {
        event_id: u32,
        vehicle_id: u32,
        gravity: Option<[f32; 3]>,
    },
    // The ghost mode `vehicle_id` takes from the player who moves it (ADR 0135), None while nobody does: it is then solid
    // for everyone. To everyone it is streamed to, on a change and after a show.
    VehicleGhost {
        event_id: u32,
        vehicle_id: u32,
        ghost: Option<u32>,
    },
    // Remove one weapon from the recipient's own player (fists if it was held). `rev` as in `GiveWeapon`, same for every
    // weapon packet below.
    TakeWeapon {
        event_id: u32,
        weapon_type: u32,
        rev: u16,
    },
    // Set a weapon's TOTAL ammo; no-op if not held. `clip`: `AMMO_CLIP_UNSET` = keep the client's clip <= total clamp,
    // otherwise written (facade-validated clip <= ammo).
    SetWeaponAmmo {
        event_id: u32,
        weapon_type: u32,
        ammo: u32,
        clip: u16,
        rev: u16,
    },
    // Remove ALL weapons from the RECIPIENT'S OWN local player, reliable event lane. Recipient-implicit;
    // the recipient wipes its inventory and ends up unarmed.
    ClearWeapons {
        event_id: u32,
        rev: u16,
    },
    // Hold a weapon by type if owned (0 = fists); otherwise no-op.
    SetArmedWeapon {
        event_id: u32,
        weapon_type: u32,
        rev: u16,
    },
    // Absolute money of the recipient's own player (MIN_MONEY..=MAX_MONEY), re-asserted every frame. Runtime only (a
    // fresh connect shows 0); the server keeps the value across respawns. `give_money` sends a server-computed balance.
    SetMoney {
        event_id: u32,
        amount: i32,
    },
    // Named animation on `id`'s ped, broadcast to every spawned client INCLUDING the subject (own id -> local ped).
    // `player_token` guards reused ids. `lib`/`name` NUL-padded ASCII; unknown = silent no-op. `flags` = ANIM_FLAG_*;
    // `time` ms (0 = to the end / forever when looped). Stored server state: a late-join replay carries `elapsed_ms` > 0 and
    // the stored `speed`.
    ApplyAnimation {
        id: u32,
        player_token: u32,
        event_id: u32,
        lib: [u8; ANIM_NAME_LEN],
        name: [u8; ANIM_NAME_LEN],
        delta: f32,
        flags: u8,
        time: u32,
        speed: f32,
        elapsed_ms: u32,
    },
    // Stop the named animation on `id`'s ped; no-op with nothing playing.
    ClearAnimations {
        id: u32,
        player_token: u32,
        event_id: u32,
    },
    // Seek the subject's CURRENT animation to `progress` (0..=1). Rejected with nothing playing; a client still
    // streaming the block caches it.
    SetAnimationProgress {
        id: u32,
        player_token: u32,
        event_id: u32,
        progress: f32,
    },
    // Re-pace the subject's CURRENT animation: `speed` rate multiplier (0 paused ..= MAX_ANIM_SPEED).
    SetAnimationSpeed {
        id: u32,
        player_token: u32,
        event_id: u32,
        speed: f32,
    },
    // Walking style of the recipient's own player (0 = default); stored, and sent to others in `PlayerTraits`.
    SetWalkingStyle {
        event_id: u32,
        style: u8,
    },
    // The clothing of the subject (the recipient itself or a player shown to it): its item per slot, 0 for none
    // (`outfit_ok`). A show and every change send it.
    PlayerClothes {
        id: u32,
        player_token: u32,
        event_id: u32,
        items: [u16; CLOTHING_SLOTS],
    },
    // Fighting style of the recipient's own player; stored, and sent to others in `PlayerTraits`.
    SetFightingStyle {
        event_id: u32,
        style: u8,
    },
    // Headless state of the recipient's own player; stored, and sent to others in `PlayerTraits`.
    SetHeadless {
        event_id: u32,
        headless: bool,
    },
    // The damage classes the recipient's own player is protected from (ADR 0133); stored, and sent to others in
    // `PlayerTraits`.
    SetDamageProof {
        event_id: u32,
        classes: u8,
    },
    // The controls (`CONTROL_*`) the recipient's own player may not use. Stored by the server; no one else needs them,
    // the relayed frames carry none of their keys.
    SetDisabledControls {
        event_id: u32,
        controls: u16,
    },
    // Whom the recipient's own player passes through (`GHOST_NONE`, `GHOST_EVERYONE` or a group, ADR 0135); stored, and
    // sent to others in `PlayerTraits`.
    SetGhost {
        event_id: u32,
        ghost: u32,
    },
    // How the subject's nametag looks to this recipient: the whole state, from the server's copy. It also carries the
    // subject's name, which the relayed frames do not: a show and every rename send it.
    PlayerNametag {
        id: u32,
        player_token: u32,
        event_id: u32,
        shown: bool,
        distance: f32,
        text: [u8; NAMETAG_TEXT_LEN],
        color: u32, // 0xRRGGBB or PLAYER_COLOR_DEFAULT
        name: [u8; NAME_LEN],
    },
    // Text over the subject for this recipient, from the server's copy, for the time left; time_ms 0 takes it down.
    PlayerChatBubble {
        id: u32,
        player_token: u32,
        event_id: u32,
        time_ms: u32,
        distance: f32,
        color: u32, // 0xRRGGBB or PLAYER_COLOR_DEFAULT
        text: Box<[u8; CHAT_BUBBLE_TEXT_LEN]>,
    },
    // A row of the recipient's player list. The lane's order tells generations apart: a reused id is an overwrite. The
    // recipient's own id is no row of the list: it carries the player's own name and color.
    PlayerListEntry {
        id: u32,
        event_id: u32,
        listed: bool,
        name: [u8; NAME_LEN],
        color: u32, // 0xRRGGBB or PLAYER_COLOR_DEFAULT
    },
    // The ping of rows of the recipient's player list, unreliable, applied as it arrives: 1..=PLAYER_LIST_PING_MAX_ROWS
    // rows of (id, ms), KEEPALIVE_NO_RTT before the player's first round trip.
    PlayerListPing {
        rows: Vec<(u32, u16)>,
    },
    // Whether the recipient's own player has its controls. Stored by the server; no one else needs it, the relayed frames
    // of a frozen player carry no input.
    SetFrozen {
        event_id: u32,
        frozen: bool,
    },
    // What the recipient's camera shows. Only the fields of `mode` mean anything, the rest are zero.
    SetCamera {
        event_id: u32,
        mode: u8,
        pos: [f32; 3],
        look_at: [f32; 3],
        transition_ms: u32,
        target: Option<(u32, u32)>,
        prev_action: u32,
        next_action: u32,
    },
    // Sets the recipient's own player on fire or puts it out. A command, not state: the owner's `Frame.on_fire` reports
    // whether it burns.
    SetOnFire {
        event_id: u32,
        on_fire: bool,
    },
    // The special action of the recipient's own player (`SPECIAL_ACTION_*`) at revision `rev`, which its frames echo once
    // applied. Stored; others see the owner's `Frame.special_action` as the server relays it.
    SetSpecialAction {
        event_id: u32,
        action: u8,
        rev: u16,
    },
    // Throws the recipient's own player at `vel`, units per step (`set_velocity_ok`), in its life `life` (the life
    // generation its frames carry): a later life ignores it. A command: its frames show the rest. `rev` is the physics
    // revision the client echoes in `Frame.physics_rev` once it applied it.
    SetVelocity {
        event_id: u32,
        vel: [f32; 3],
        life: u16,
        rev: u16,
    },
    // The gravity of the recipient's own body (`gravity_ok`). Stored, and sent to others in `PlayerTraits`.
    // `rev` as in `SetVelocity`.
    SetGravity {
        event_id: u32,
        gravity: f32,
        rev: u16,
    },
    // How drunk the recipient's own player is, 0 = sober. Stored; nobody else sees it.
    SetDrunkLevel {
        event_id: u32,
        level: u8,
    },
    // Stamina and lung capacity of the recipient's own player, 0..=`MAX_PLAYER_STAT`. Stored; nobody else needs them.
    SetPlayerStats {
        event_id: u32,
        stamina: u16,
        lung_capacity: u16,
    },
    // The rectangle the recipient's own player and the vehicle it drives stay in, `None` = the whole world. Stored.
    SetWorldBounds {
        event_id: u32,
        bounds: Option<([f32; 2], [f32; 2])>,
    },
    // The game sound `sound` (`sound_ok`) on the recipient's client: at `pos` in the world, on the entity
    // `attach_kind` / `attach_id` (a world sound, no `pos`), or with neither as an interface sound
    // (`play_sound_place_ok`). A command: nothing is stored.
    PlaySound {
        event_id: u32,
        sound: u16,
        pos: Option<[f32; 3]>,
        attach_kind: u8,
        attach_id: u32,
    },
    // The recipient's client plays the audio stream from `source` (`AudioSource::ok`) at `volume`, 0..=1, in place of
    // the one it had: everywhere, or at `at`, a point and the distance it is heard from. A command: nothing is stored.
    AudioStreamPlay {
        event_id: u32,
        volume: f32,
        at: Option<([f32; 3], f32)>,
        source: AudioSource,
    },
    // The recipient's client stops its audio stream.
    AudioStreamStop {
        event_id: u32,
    },
    // An audio stream placed in the world, shown or hidden (`sound_state_ok` and `AudioSource::ok` when shown): at
    // `pos`, or at the offset `pos` from the entity `attach_kind` / `attach_id`, heard up to `distance` away at `volume`.
    SoundState {
        event_id: u32,
        sound_id: u32,
        active: bool,
        volume: f32,
        pos: [f32; 3],
        distance: f32,
        attach_kind: u8,
        attach_id: u32,
        source: AudioSource,
    },
    // An explosion the gamemode made at `pos`: every recipient blows it up natively, credited to `creator` (id, token)
    // when set.
    CreateExplosion {
        event_id: u32,
        pos: [f32; 3],
        kind: u8,
        creator: Option<(u32, u32)>,
        relation: Relation, // the creator's relation to this recipient
    },
    // A projectile the gamemode launched at `origin`: every recipient creates it natively with `velocity` (and a rocket
    // oriented along `forward`), created by `creator` (id, token) when set and homing on `target` (id, life) when set.
    CreateProjectile {
        event_id: u32,
        weapon: u8,
        origin: [f32; 3],
        velocity: [f32; 3],
        forward: [f32; 3],
        creator: Option<(u32, u32)>,
        target: Option<(u32, u8)>,
        relation: Relation, // the creator's relation to this recipient
    },
    // The recipient's own satchels blow up: those thrown by its C->S reliable events up to `through_event`.
    DetonateSatchels {
        event_id: u32,
        through_event: u32,
    },
    // The recipient's own satchels thrown by its C->S reliable events `from_event..=through_event` go away without a
    // blast; `from_event` 0 takes those the server never heard of too.
    DestroySatchels {
        event_id: u32,
        from_event: u32,
        through_event: u32,
    },
    // The recipient left its virtual world or interior: what it had there that the new scope does not (projectiles in
    // flight, fire) goes on its copy, and a throw it sent before receiving this belongs to the scope it left.
    ScopeChanged {
        event_id: u32,
    },
    // A fire the gamemode lit at `pos`: every recipient starts it natively at strength `size` and burns it on its own,
    // credited to `creator` (id, token) when set.
    CreateFire {
        event_id: u32,
        pos: [f32; 3],
        size: f32,
        creator: Option<(u32, u32)>,
        relation: Relation, // the creator's relation to this recipient
    },
    // Every recipient puts out the fires within `radius` of `pos` but those burning a ped.
    ExtinguishFire {
        event_id: u32,
        pos: [f32; 3],
        radius: f32,
    },
    // The properties the gamemode set on hitscan `weapon` at skill tier `skill`: bit i of `mask` = property i set to
    // `values[i]` (`WEAPON_PROPERTY_RANGES`), the others 0 and the game's own. `rev` is the properties revision with this
    // entry in force, which the client echoes in its shots. To everyone on each change; after the connect, for each entry
    // with any set (at least one when the revision is not 0). `following`: how many more entries of the same revision come
    // right after this one (a change: 0); the revision is whole with the last.
    WeaponProperties {
        event_id: u32,
        weapon: u8,
        skill: u8,
        mask: u16,
        values: [f32; WEAPON_PROPERTIES],
        rev: u16,
        following: u8,
    },
}

impl Inbound {
    /// Decodes one datagram. `None` for empty, wrong-length or unknown packets, and for values the packet's section
    /// drops at decode, such as a non-finite `Frame`; a section that checks its values later says so.
    pub fn decode(buf: &[u8]) -> Option<Inbound> {
        let (&id, payload) = buf.split_first()?;
        Self::decode_player(id, payload)
            .or_else(|| Self::decode_vehicles(id, payload))
            .or_else(|| Self::decode_combat(id, payload))
            .or_else(|| Self::decode_connection(id, payload))
            .or_else(|| Self::decode_world(id, payload))
            .or_else(|| Self::decode_ui(id, payload))
            .or_else(|| Self::decode_resources(id, payload))
            .or_else(|| Self::decode_editor(id, payload))
    }

    /// Encodes a client→server packet (mirror of `decode`; used by tests and test clients).
    pub fn encode(&self) -> Vec<u8> {
        self.encode_player()
            .or_else(|| self.encode_vehicles())
            .or_else(|| self.encode_combat())
            .or_else(|| self.encode_connection())
            .or_else(|| self.encode_world())
            .or_else(|| self.encode_ui())
            .or_else(|| self.encode_resources())
            .or_else(|| self.encode_editor())
            .expect("every inbound packet has an encoder")
    }

    /// The packet's position in the sender's reliable stream; `None` for an unreliable packet. No wildcard: a new packet
    /// has to be sorted here, as the listener keeps the reliable ones apart from what it may drop under load.
    pub fn event_id(&self) -> Option<u32> {
        match *self {
            Inbound::ClientChat { event_id, .. }
            | Inbound::LethalDamageReport { event_id, .. }
            | Inbound::ProjectileCreate { event_id, .. }
            | Inbound::SatchelDetonate { event_id }
            | Inbound::StealthKillRequest { event_id, .. }
            | Inbound::PickupTouch { event_id, .. }
            | Inbound::VehicleEnter { event_id, .. }
            | Inbound::VehicleExit { event_id, .. }
            | Inbound::VehicleExplode { event_id, .. }
            | Inbound::VehicleDamage { event_id, .. }
            | Inbound::VehicleControl { event_id, .. }
            | Inbound::VehicleTow { event_id, .. }
            | Inbound::VehicleWinch { event_id, .. }
            | Inbound::VehicleRemoteExit { event_id, .. }
            | Inbound::VehicleRemoteEnter { event_id, .. }
            | Inbound::ClientCommand { event_id, .. }
            | Inbound::ActionInput { event_id, .. }
            | Inbound::DialogResponse { event_id, .. }
            | Inbound::DialogFormResponse { event_id, .. }
            | Inbound::EntityEdit { event_id, .. }
            | Inbound::StudioAction { event_id, .. }
            | Inbound::MenuInput { event_id, .. }
            | Inbound::PlayerListShown { event_id, .. }
            | Inbound::OfferResponse { event_id, .. }
            | Inbound::RedirectResponse { event_id, .. }
            | Inbound::DeathReport { event_id, .. }
            | Inbound::ViewStatus { event_id, .. }
            | Inbound::ViewAction { event_id, .. }
            | Inbound::AuthAssertion { event_id, .. }
            | Inbound::PlayerWaypoint { event_id, .. }
            | Inbound::WaterApplied { event_id, .. } => Some(event_id),
            Inbound::ClientHello { .. }
            | Inbound::PlayerSync { .. }
            | Inbound::ClientAck { .. }
            | Inbound::WeaponShot { .. }
            | Inbound::VehicleShot { .. }
            | Inbound::DamageReport(_)
            | Inbound::ActorDamage { .. }
            | Inbound::RespawnRequest
            | Inbound::RequestSpawn
            | Inbound::VehicleFrame { .. }
            | Inbound::EditCamera { .. }
            | Inbound::ClientPong { .. } => None,
        }
    }
}

/// A `ReliableBundle`'s `event_id` and its packets' bytes; `None` unless the framing is exact: two packets or more, none
/// empty or itself a bundle, and the lengths adding up to the datagram.
fn split_bundle(buf: &[u8]) -> Option<(u32, Vec<&[u8]>)> {
    let mut r = Reader::new(buf.get(1..)?);
    let event_id = r.u32()?;
    let count = usize::from(r.u8()?);
    if count < 2 {
        return None;
    }
    let mut packets = Vec::with_capacity(count);
    for _ in 0..count {
        let len = usize::from(r.u16()?);
        let packet = r.take(len)?;
        if packet.first().is_none_or(|&id| id == PKT_RELIABLE_BUNDLE) {
            return None;
        }
        packets.push(packet);
    }
    r.finish((event_id, packets))
}

impl Outbound {
    /// The packet's position in the recipient's reliable stream; `None` for an unreliable packet. No wildcard: a new
    /// packet has to be sorted here, as bundling and every client's acks depend on it.
    pub fn event_id(&self) -> Option<u32> {
        match *self {
            Outbound::PlayerStreamOut { event_id, .. }
            | Outbound::ChatMessage { event_id, .. }
            | Outbound::RemoteProjectileCreate { event_id, .. }
            | Outbound::RemoteSatchelDetonate { event_id, .. }
            | Outbound::RemoteStealthKill { event_id, .. }
            | Outbound::PlayerSkills { event_id, .. }
            | Outbound::SetWanted { event_id, .. }
            | Outbound::PickupSync { event_id, .. }
            | Outbound::VehicleSync { event_id, .. }
            | Outbound::VehicleOccupancy { event_id, .. }
            | Outbound::VehicleSyncer { event_id, .. }
            | Outbound::VehicleDeath { event_id, .. }
            | Outbound::RemoteVehicleDamage { event_id, .. }
            | Outbound::VehicleHealth { event_id, .. }
            | Outbound::VehicleTrailer { event_id, .. }
            | Outbound::VehicleLift { event_id, .. }
            | Outbound::TrainState { event_id, .. }
            | Outbound::VehicleRemote { event_id, .. }
            | Outbound::VehicleParams { event_id, .. }
            | Outbound::VehicleMovingParts { event_id, .. }
            | Outbound::AuthAccepted { event_id, .. }
            | Outbound::TeleportPlayer { event_id, .. }
            | Outbound::GiveWeapon { event_id, .. }
            | Outbound::GiveHealth { event_id, .. }
            | Outbound::GiveArmor { event_id, .. }
            | Outbound::ServerMessage { event_id, .. }
            | Outbound::UiTheme { event_id, .. }
            | Outbound::PlatformKeys { event_id, .. }
            | Outbound::VoicePolicy { event_id, .. }
            | Outbound::VoiceChannels { event_id, .. }
            | Outbound::ActionDeclare { event_id, .. }
            | Outbound::ActionRemove { event_id, .. }
            | Outbound::Label3D { event_id, .. }
            | Outbound::Checkpoint { event_id, .. }
            | Outbound::WorldMarker { event_id, .. }
            | Outbound::Blip { event_id, .. }
            | Outbound::GangZone { event_id, .. }
            | Outbound::ColshapeShape { event_id, .. }
            | Outbound::BuildingRemoval { event_id, .. }
            | Outbound::WaterLevel { event_id, .. }
            | Outbound::WorldGravity { event_id, .. }
            | Outbound::WorldProperties { event_id, .. }
            | Outbound::WorldCeilings { event_id, .. }
            | Outbound::WorldGameSpeed { event_id, .. }
            | Outbound::TrafficLights { event_id, .. }
            | Outbound::ModelDrawDistances { event_id, .. }
            | Outbound::ModelHours { event_id, .. }
            | Outbound::ModelPhysics { event_id, .. }
            | Outbound::SurfaceProperties { event_id, .. }
            | Outbound::EntityTextures { event_id, .. }
            | Outbound::ResourceImages { event_id, .. }
            | Outbound::ResourceScreens { event_id, .. }
            | Outbound::ScreenData { event_id, .. }
            | Outbound::ResourceHud { event_id, .. }
            | Outbound::HudData { event_id, .. }
            | Outbound::ScreenCamera { event_id, .. }
            | Outbound::ResourceAnimations { event_id, .. }
            | Outbound::AnimationReplacements { event_id, .. }
            | Outbound::ResourceFiles { event_id, .. }
            | Outbound::ResourceModels { event_id, .. }
            | Outbound::ResourceTextures { event_id, .. }
            | Outbound::ResourceLooks { event_id, .. }
            | Outbound::ResourceEffects { event_id, .. }
            | Outbound::EffectValues { event_id, .. }
            | Outbound::EntityEffects { event_id, .. }
            | Outbound::ResourceClothes { event_id, .. }
            | Outbound::ResourceRemove { event_id, .. }
            | Outbound::ViewOpen { event_id, .. }
            | Outbound::ViewClose { event_id, .. }
            | Outbound::ViewData { event_id, .. }
            | Outbound::SetWaypoint { event_id, .. }
            | Outbound::ObjectState { event_id, .. }
            | Outbound::ActorState { event_id, .. }
            | Outbound::EffectState { event_id, .. }
            | Outbound::WorldWeaponState { event_id, .. }
            | Outbound::EditState { event_id, .. }
            | Outbound::StudioState { event_id, .. }
            | Outbound::StudioRows { event_id, .. }
            | Outbound::StudioForm { event_id, .. }
            | Outbound::StudioAnswer { event_id, .. }
            | Outbound::MenuItems { event_id, .. }
            | Outbound::MenuShow { event_id, .. }
            | Outbound::MenuHide { event_id, .. }
            | Outbound::OfferShow { event_id, .. }
            | Outbound::RedirectOffer { event_id, .. }
            | Outbound::OfferHide { event_id, .. }
            | Outbound::ObjectiveMarker { event_id, .. }
            | Outbound::HudGauge { event_id, .. }
            | Outbound::HudSpeedometer { event_id, .. }
            | Outbound::GameHud { event_id, .. }
            | Outbound::DialogShow { event_id, .. }
            | Outbound::DialogForm { event_id, .. }
            | Outbound::DialogHide { event_id, .. }
            | Outbound::DialogTableRows { event_id, .. }
            | Outbound::DialogTable { event_id, .. }
            | Outbound::HudAnnouncement { event_id, .. }
            | Outbound::HudCountdown { event_id, .. }
            | Outbound::HudStatusLine { event_id, .. }
            | Outbound::HudKillFeedAdd { event_id, .. }
            | Outbound::HudKillFeedClear { event_id, .. }
            | Outbound::HudProgress { event_id, .. }
            | Outbound::HudNotificationAdd { event_id, .. }
            | Outbound::HudNotificationClear { event_id, .. }
            | Outbound::ActionPrompt { event_id, .. }
            | Outbound::PlayerWasted { event_id, .. }
            | Outbound::PlayerSpawned { event_id, .. }
            | Outbound::SetHealth { event_id, .. }
            | Outbound::SetArmor { event_id, .. }
            | Outbound::SetSkin { event_id, .. }
            | Outbound::SetTime { event_id, .. }
            | Outbound::SetWeather { event_id, .. }
            | Outbound::RunClock { event_id, .. }
            | Outbound::DriveByIntervals { event_id, .. }
            | Outbound::DamageMultipliers { event_id, .. }
            | Outbound::WeaponGlitches { event_id, .. }
            | Outbound::ReloadWeapon { event_id, .. }
            | Outbound::GarageDoors { event_id, .. }
            | Outbound::VehicleTuning { event_id, .. }
            | Outbound::VehicleHandling { event_id, .. }
            | Outbound::VehicleTransform { event_id, .. }
            | Outbound::VehicleColors { event_id, .. }
            | Outbound::VehicleDirt { event_id, .. }
            | Outbound::VehicleGravity { event_id, .. }
            | Outbound::VehicleGhost { event_id, .. }
            | Outbound::TakeWeapon { event_id, .. }
            | Outbound::SetWeaponAmmo { event_id, .. }
            | Outbound::ClearWeapons { event_id, .. }
            | Outbound::SetArmedWeapon { event_id, .. }
            | Outbound::SetMoney { event_id, .. }
            | Outbound::ApplyAnimation { event_id, .. }
            | Outbound::ClearAnimations { event_id, .. }
            | Outbound::SetAnimationProgress { event_id, .. }
            | Outbound::SetAnimationSpeed { event_id, .. }
            | Outbound::SetWalkingStyle { event_id, .. }
            | Outbound::SetFightingStyle { event_id, .. }
            | Outbound::PlayerClothes { event_id, .. }
            | Outbound::PlayerTraits { event_id, .. }
            | Outbound::SetHeadless { event_id, .. }
            | Outbound::SetDamageProof { event_id, .. }
            | Outbound::SetGhost { event_id, .. }
            | Outbound::SetDisabledControls { event_id, .. }
            | Outbound::PlayerNametag { event_id, .. }
            | Outbound::PlayerChatBubble { event_id, .. }
            | Outbound::PlayerListEntry { event_id, .. }
            | Outbound::SetFrozen { event_id, .. }
            | Outbound::SetCamera { event_id, .. }
            | Outbound::SetOnFire { event_id, .. }
            | Outbound::SetSpecialAction { event_id, .. }
            | Outbound::SetVelocity { event_id, .. }
            | Outbound::SetGravity { event_id, .. }
            | Outbound::SetDrunkLevel { event_id, .. }
            | Outbound::SetPlayerStats { event_id, .. }
            | Outbound::SetWorldBounds { event_id, .. }
            | Outbound::PlaySound { event_id, .. }
            | Outbound::AudioStreamPlay { event_id, .. }
            | Outbound::AudioStreamStop { event_id, .. }
            | Outbound::SoundState { event_id, .. }
            | Outbound::CreateExplosion { event_id, .. }
            | Outbound::CreateProjectile { event_id, .. }
            | Outbound::DetonateSatchels { event_id, .. }
            | Outbound::DestroySatchels { event_id, .. }
            | Outbound::ScopeChanged { event_id, .. }
            | Outbound::CreateFire { event_id, .. }
            | Outbound::ExtinguishFire { event_id, .. }
            | Outbound::WeaponProperties { event_id, .. } => Some(event_id),
            Outbound::ServerKeepalive { .. }
            | Outbound::ServerHello { .. }
            | Outbound::JoinQueued { .. }
            | Outbound::RemotePlayerSync { .. }
            | Outbound::PlayerLeave { .. }
            | Outbound::ServerAck { .. }
            | Outbound::RemoteWeaponShot { .. }
            | Outbound::RemoteVehicleShot { .. }
            | Outbound::RespawnPlayer { .. }
            | Outbound::SpawnPlayer { .. }
            | Outbound::RemoteVehicleFrame { .. }
            | Outbound::PlayerListPing { .. }
            | Outbound::ConnectReject { .. }
            | Outbound::KickNotify { .. } => None,
        }
    }

    /// Encodes a `ReliableBundle`: the encoded reliable packets `packets`, all at the stream position `event_id`, in
    /// order. docs/protocol/README.md §Reliable bundle.
    pub fn encode_bundle(event_id: u32, packets: &[Vec<u8>]) -> Vec<u8> {
        debug_assert!((2..=RELIABLE_BUNDLE_MAX_COUNT).contains(&packets.len()));
        let mut b = Writer::new(PKT_RELIABLE_BUNDLE);
        b.put(event_id);
        b.u8(packets.len() as u8);
        for packet in packets {
            b.put(packet.len() as u16);
            b.bytes(packet);
        }
        b.finish()
    }

    /// Decodes a Server → Client datagram: its packet, or the packets of a `ReliableBundle` in order. `None` for a
    /// malformed datagram or bundle framing; a bundled packet that is malformed, or a reliable packet off the bundle's
    /// `event_id`, is left out, as the client drops it.
    pub fn decode_datagram(buf: &[u8]) -> Option<Vec<Outbound>> {
        if buf.first() != Some(&PKT_RELIABLE_BUNDLE) {
            return Outbound::decode(buf).map(|p| vec![p]);
        }
        let (event_id, packets) = split_bundle(buf)?;
        Some(
            packets
                .into_iter()
                .filter_map(Outbound::decode)
                .filter(|p| p.event_id().is_none_or(|id| id == event_id))
                .collect(),
        )
    }

    /// Encodes to wire bytes.
    pub fn encode(&self) -> Vec<u8> {
        self.encode_player()
            .or_else(|| self.encode_vehicles())
            .or_else(|| self.encode_combat())
            .or_else(|| self.encode_connection())
            .or_else(|| self.encode_world())
            .or_else(|| self.encode_ui())
            .or_else(|| self.encode_resources())
            .or_else(|| self.encode_editor())
            .or_else(|| self.encode_voice())
            .expect("every outbound packet has an encoder")
    }

    /// Decodes a server→client packet (mirror of `encode`; used by tests and test clients).
    pub fn decode(buf: &[u8]) -> Option<Outbound> {
        let (&id, payload) = buf.split_first()?;
        Self::decode_player(id, payload)
            .or_else(|| Self::decode_vehicles(id, payload))
            .or_else(|| Self::decode_combat(id, payload))
            .or_else(|| Self::decode_connection(id, payload))
            .or_else(|| Self::decode_world(id, payload))
            .or_else(|| Self::decode_ui(id, payload))
            .or_else(|| Self::decode_resources(id, payload))
            .or_else(|| Self::decode_editor(id, payload))
            .or_else(|| Self::decode_voice(id, payload))
    }
}

#[cfg(test)]
mod tests;
