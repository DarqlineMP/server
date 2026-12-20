//! What the gamemode passes for a vehicle: the spec it is created from, its variant, its switchable params and doors,
//! its params for one player, the winch kinds of a helicopter and how its nitro burns.

/// The caller-supplied description of a vehicle to create (the roster assigns the id and takes the scope).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleSpec {
    pub model: u16,
    pub pos: [f32; 3],
    pub heading: f32,
    pub colors: [u8; 2],
    /// A train: it faces along its track (ignored for other vehicles).
    pub clockwise: bool,
    /// The extras it shows; None picks them at random by the model's rules, as the game does.
    pub variant: Option<VehicleVariant>,
    /// Its dirt level, 0 ..= `MAX_VEHICLE_DIRT`; None picks one at random, as the game does.
    pub dirt: Option<u8>,
    /// Whether it starts damage-proof (ADR 0134).
    pub damage_proof: bool,
}

/// The extras a vehicle shows, the same on every client: two of its model's alternative parts (the frames `extra1` ..
/// `extra6`, by index from 0), None for none.
pub type VehicleVariant = [Option<u8>; 2];

/// One server-owned param of a vehicle, switched on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleParam {
    Engine,
    Lights,
    Locked,
    /// Open (on) or close (off) one door.
    Door(VehicleDoor),
    /// The alarm sounds while on.
    Alarm,
    /// The siren of a vehicle that has one.
    Siren,
}

/// The doors of a vehicle, in wire bit order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleDoor {
    Bonnet,
    Boot,
    FrontLeft,
    FrontRight,
    RearLeft,
    RearRight,
}

/// How the nitro of a vehicle burns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NitroMode {
    /// Charge by charge, as the game burns it: a press lights a charge for 20 s, and the next one lights once the tank
    /// has refilled.
    #[default]
    Charges,
    /// While its pilot holds the Nitro key, going out on the release, with no charges spent.
    Hold,
}

/// The gamemode's params of one vehicle for one player alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerVehicleParams {
    /// Its own lock: Some overrides the vehicle's for this player, None follows it.
    pub locked: Option<bool>,
    /// The objective marker over the vehicle, shown to this player only.
    pub objective: bool,
}

/// A helicopter's winch: the magnet (lifts cars, monster trucks, motorbikes, the Dinghy and the Vortex) or the small
/// magnet (lifts only the RC Tiger).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Winch {
    Magnet,
    SmallMagnet,
}
