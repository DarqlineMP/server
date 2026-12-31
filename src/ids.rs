//! Server-domain handles of the elements the server owns: opaque newtypes over the ids it assigns, so the API
//! speaks `PlayerId` or `VehicleId` instead of a bare `u32`.

/// Server-domain handle for a player: the server-assigned `player_id`. Opaque-ish newtype so the API speaks
/// `PlayerId` instead of a bare `u32` (the "player handle" the lifecycle roadmap refers to).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlayerId(pub u32);

/// Server-domain handle for a 3D text label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LabelId(pub u32);

/// Server-domain handle for a map blip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlipId(pub u32);

/// Server-domain handle for a gang zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GangZoneId(pub u32);

/// Server-domain handle for a removal of the game's buildings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuildingRemovalId(pub u32);

/// Server-domain handle for a sea level a resource set for a world scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SeaLevelId(pub u32);

/// Server-domain handle for a gravity a resource set for a world scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldGravityId(pub u32);

/// Server-domain handle for a set of world properties a resource set for a world scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldPropertiesId(pub u32);

/// Server-domain handle for the flight ceilings a resource set for a world scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldCeilingsId(pub u32);

/// Server-domain handle for a game speed a resource set for a world scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldGameSpeedId(pub u32);

/// Server-domain handle for the traffic lights a resource set for a world scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrafficLightsId(pub u32);

/// Server-domain handle for a checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CheckpointId(pub u32);

/// Server-domain handle for a world marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldMarkerId(pub u32);

/// Server-domain handle for an audio stream placed in the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SoundId(pub u32);

/// Server-domain handle for an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjectId(pub u32);

/// Server-domain handle for a static actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActorId(pub u32);

/// Server-domain handle for a world weapon: a weapon that stands in the world on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldWeaponId(pub u32);

/// Server-domain handle for a preset visual effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EffectId(pub u32);

/// Server-domain handle for a colshape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ColshapeId(pub u32);

/// Server-domain handle for a team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TeamId(pub u32);

/// Server-domain handle for a voice channel; the same number names it on the voice plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VoiceChannelId(pub u32);

/// Server-domain handle for one show of a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DialogId(pub u32);

/// Server-domain handle for one opening of a resource view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewId(pub u32);

/// Server-domain handle for an on-screen marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MarkerId(pub u32);

/// Server-domain handle for one show of a menu; steps between its levels keep it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MenuId(pub u32);

/// Server-domain handle for one show of an offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OfferId(pub u32);

/// Server-domain handle for one move to another server offered to a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RedirectId(pub u32);

/// Server-domain handle for a server-owned pickup (its registry id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PickupId(pub u32);

/// Server-domain handle for a server-owned vehicle (its registry id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VehicleId(pub u32);
