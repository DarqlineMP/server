//! Element tree for events and ownership: `root`, `resource`, `resource_root`, plus player/pickup source nodes built per
//! dispatch (identity = server id, parent fixed at dispatch time).

use mlua::{AnyUserData, MetaMethod, UserData, UserDataMethods};

use super::ResourceId;

/// Identity of a node in the element tree. Lua only ever sees opaque handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ElementId {
    Root,
    Resource(ResourceId),
    ResourceRoot(ResourceId),
    /// A player, as the source of player_* events. Parented to root.
    Player(u32),
    /// A pickup, as the source of pickup_interact. A resource-created
    /// pickup is parented to its owner's resource_root, so handlers attached
    /// there see it; an unowned (operator) pickup is parented to root.
    Pickup {
        id: u32,
        owner: Option<ResourceId>,
    },
    /// A checkpoint, as the source of checkpoint_enter / checkpoint_leave. Parented like a pickup.
    Checkpoint {
        id: u32,
        owner: Option<ResourceId>,
    },
    /// A world marker, as the source of world_marker_enter / world_marker_leave. Parented like a pickup.
    WorldMarker {
        id: u32,
        owner: Option<ResourceId>,
    },
    /// A colshape, as the source of colshape_enter / colshape_leave. Parented like a pickup.
    Colshape {
        id: u32,
        owner: Option<ResourceId>,
    },
    /// An object, as the source of object_move_end. Parented like a pickup.
    Object {
        id: u32,
        owner: Option<ResourceId>,
    },
    /// A vehicle, as the source of vehicle_death. Parented
    /// like a pickup: to its creating resource's resource_root, else to root.
    Vehicle {
        id: u32,
        owner: Option<ResourceId>,
    },
    /// A gang zone, as the source of entity_select / entity_edit. Parented like a pickup.
    GangZone {
        id: u32,
        owner: Option<ResourceId>,
    },
    /// A voice channel, as the source of voice_channel_join / voice_channel_leave. Parented like a pickup.
    VoiceChannel {
        id: u32,
        owner: Option<ResourceId>,
    },
}

impl ElementId {
    fn label(self) -> String {
        match self {
            ElementId::Root => "root".into(),
            ElementId::Resource(id) => format!("resource:{}", id.0),
            ElementId::ResourceRoot(id) => format!("resource_root:{}", id.0),
            ElementId::Player(id) => format!("player:{id}"),
            ElementId::Pickup { id, .. } => format!("pickup:{id}"),
            ElementId::Vehicle { id, .. } => format!("vehicle:{id}"),
            ElementId::Checkpoint { id, .. } => format!("checkpoint:{id}"),
            ElementId::WorldMarker { id, .. } => format!("world_marker:{id}"),
            ElementId::Colshape { id, .. } => format!("colshape:{id}"),
            ElementId::Object { id, .. } => format!("object:{id}"),
            ElementId::GangZone { id, .. } => format!("gang_zone:{id}"),
            ElementId::VoiceChannel { id, .. } => format!("voice_channel:{id}"),
        }
    }
}

/// Parent link of the tree: resource_root -> resource -> root.
pub(crate) fn parent(of: ElementId) -> Option<ElementId> {
    match of {
        ElementId::Root => None,
        ElementId::Resource(_) => Some(ElementId::Root),
        ElementId::ResourceRoot(id) => Some(ElementId::Resource(id)),
        ElementId::Player(_) => Some(ElementId::Root),
        ElementId::Pickup { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::Pickup { owner: None, .. } => Some(ElementId::Root),
        ElementId::Vehicle { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::Vehicle { owner: None, .. } => Some(ElementId::Root),
        ElementId::Checkpoint { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::Checkpoint { owner: None, .. } => Some(ElementId::Root),
        ElementId::WorldMarker { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::WorldMarker { owner: None, .. } => Some(ElementId::Root),
        ElementId::Colshape { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::Colshape { owner: None, .. } => Some(ElementId::Root),
        ElementId::Object { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::Object { owner: None, .. } => Some(ElementId::Root),
        ElementId::GangZone { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::GangZone { owner: None, .. } => Some(ElementId::Root),
        ElementId::VoiceChannel { owner: Some(rid), .. } => Some(ElementId::ResourceRoot(rid)),
        ElementId::VoiceChannel { owner: None, .. } => Some(ElementId::Root),
    }
}

/// True when `anc` lies on the parent chain of `of` (strict: an element is not its own ancestor).
pub(crate) fn is_ancestor(anc: ElementId, of: ElementId) -> bool {
    let mut cur = parent(of);
    while let Some(e) = cur {
        if e == anc {
            return true;
        }
        cur = parent(e);
    }
    false
}

/// Opaque Lua handle over an element. Fresh handles for the same element compare
/// equal (`__eq`), so scripts can test `source == dlmp.resource_root`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LuaElement(pub ElementId);

impl UserData for LuaElement {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaElement>().map(|o| o.0 == this.0).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(this.0.label()));
    }
}
