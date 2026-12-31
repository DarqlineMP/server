# DarqlineMP Protocol

DarqlineMP runs over an encrypted UDP connection on the game's UDP port ([Connection](connection.md#transport)): after
its handshake, `ClientHello` and `ServerHello` travel in hello frames and every other packet is one datagram, except the
frames the server relays, which share datagrams ([Packets](connection.md#session-datagrams)). Every multi-byte value is little-endian,
and every packet starts with `packet_id: u8`. The current wire revision is **`PROTOCOL_VERSION = 271`** (`u16`). The
server compares it only during the [handshake](connection.md#handshake), by strict equality: a `ClientHello` with any
other revision gets no `ServerHello`. The revision is unrelated to the release versions of the client and the server;
those are not sent on the wire and do not decide compatibility. The connection authenticates and encrypts every packet
([ADR 0066](../adr/0066-encrypted-game-connection.md)); stale-packet protection and strict validation are set out in
[ADR 0004](../adr/0004-protocol-v2-envelope.md).

This specification describes only the current format.

Golden examples of every packet live in [`../fixtures/protocol/`](../fixtures/protocol/), one `.bin` file per packet
(a few packets have extra variants). The server's codec writes them and its tests check that encoding still produces
the same bytes; every other implementation can check itself against the same files. Each packet section links its
examples.

## Pages

- [Connection](connection.md): handshake, server query, player IDs, disconnect, acks and keepalive, authentication.
- [Player](player.md): the player's own state and its relay, streaming, spawn and death, the server-applied player
  state, and sounds.
- [Combat](combat.md): shots, projectiles, damage, health and armor, weapons, explosions and fire.
- [Vehicles](vehicles.md): vehicle state relay, seats, damage, attachments, trains and the server-applied vehicle
  state.
- [World](world.md): pickups, clock and weather, garage doors, world markers, colshapes, objects, world weapons and
  waypoints.
- [Chat, HUD and dialogs](ui.md): chat and commands, nametags, the player list, actions, dialogs, menus, offers and HUD
  elements.
- [Resource files and views](resources.md): resource client files and resource views.
- [Map editing](editor.md): the in-game map editor and its Studio.
- [Secure control channel](control-channel.md): the TLS connection next to the game connection, for login requests and
  the remote console. It has a revision of its own.
- [Voice](voice.md): the voice frames of the game connection, and the packets that tell a player its voice policy and
  channels.

## Packet IDs

| ID | Name | Direction | Page |
|----|------|-----------|------|
| 0x01 | [ClientHello](connection.md#clienthello-0x01) | Client → Server | [Connection](connection.md) |
| 0x02 | [ServerHello](connection.md#serverhello-0x02) | Server → Client | [Connection](connection.md) |
| 0x03 | [PlayerSync](player.md#playersync-0x03) | Client → Server | [Player](player.md) |
| 0x04 | [RemotePlayerSync](player.md#remoteplayersync-0x04) | Server → Client | [Player](player.md) |
| 0x06 | [PlayerLeave](connection.md#playerleave-0x06) | Server → Client | [Connection](connection.md) |
| 0x07 | [ClientChat](ui.md#clientchat-0x07) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0x08 | [ChatMessage](ui.md#chatmessage-0x08) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x09 | [WeaponShot](combat.md#weaponshot-0x09) | Client → Server | [Combat](combat.md) |
| 0x0A | [RemoteWeaponShot](combat.md#remoteweaponshot-0x0a) | Server → Client | [Combat](combat.md) |
| 0x0B | [DamageReport](combat.md#damagereport-0x0b) | Client → Server | [Combat](combat.md) |
| 0x0C | [RespawnRequest](player.md#respawnrequest-0x0c) | Client → Server | [Player](player.md) |
| 0x0D | [RespawnPlayer](player.md#respawnplayer-0x0d) | Server → Client | [Player](player.md) |
| 0x0E | [ClientAck](connection.md#clientack-0x0e) | Client → Server | [Connection](connection.md) |
| 0x0F | [ServerAck](connection.md#serverack-0x0f) | Server → Client | [Connection](connection.md) |
| 0x10 | [PlayerSkills](player.md#playerskills-0x10) | Server → Client | [Player](player.md) |
| 0x11 | [SetWanted](player.md#setwanted-0x11) | Server → Client | [Player](player.md) |
| 0x12 | [PickupSync](world.md#pickupsync-0x12) | Server → Client | [World](world.md) |
| 0x13 | [PickupTouch](world.md#pickuptouch-0x13) | Client → Server | [World](world.md) |
| 0x14 | [KickNotify](connection.md#kicknotify-0x14) | Server → Client | [Connection](connection.md) |
| 0x15 | [TeleportPlayer](player.md#teleportplayer-0x15) | Server → Client | [Player](player.md) |
| 0x16 | [GiveWeapon](combat.md#giveweapon-0x16) | Server → Client | [Combat](combat.md) |
| 0x17 | [GiveHealth](combat.md#givehealth-0x17--givearmor-0x18) | Server → Client | [Combat](combat.md) |
| 0x18 | [GiveArmor](combat.md#givehealth-0x17--givearmor-0x18) | Server → Client | [Combat](combat.md) |
| 0x19 | [ClientCommand](ui.md#clientcommand-0x19) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0x1A | [ServerMessage](ui.md#servermessage-0x1a) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x1B | [DeathReport](player.md#deathreport-0x1b) | Client → Server | [Player](player.md) |
| 0x1C | [PlayerWasted](player.md#playerwasted-0x1c) | Server → Client | [Player](player.md) |
| 0x1D | [PlayerSpawned](player.md#playerspawned-0x1d) | Server → Client | [Player](player.md) |
| 0x1E | [SetHealth](combat.md#sethealth-0x1e--setarmor-0x1f) | Server → Client | [Combat](combat.md) |
| 0x1F | [SetArmor](combat.md#sethealth-0x1e--setarmor-0x1f) | Server → Client | [Combat](combat.md) |
| 0x20 | [SetSkin](player.md#setskin-0x20) | Server → Client | [Player](player.md) |
| 0x21 | [SetTime](world.md#settime-0x21) | Server → Client | [World](world.md) |
| 0x22 | [SetWeather](world.md#setweather-0x22) | Server → Client | [World](world.md) |
| 0x23 | [RunClock](world.md#runclock-0x23) | Server → Client | [World](world.md) |
| 0x24 | [TakeWeapon](combat.md#takeweapon-0x24--setweaponammo-0x25--clearweapons-0x26--setarmedweapon-0x27) | Server → Client | [Combat](combat.md) |
| 0x25 | [SetWeaponAmmo](combat.md#takeweapon-0x24--setweaponammo-0x25--clearweapons-0x26--setarmedweapon-0x27) | Server → Client | [Combat](combat.md) |
| 0x26 | [ClearWeapons](combat.md#takeweapon-0x24--setweaponammo-0x25--clearweapons-0x26--setarmedweapon-0x27) | Server → Client | [Combat](combat.md) |
| 0x27 | [SetArmedWeapon](combat.md#takeweapon-0x24--setweaponammo-0x25--clearweapons-0x26--setarmedweapon-0x27) | Server → Client | [Combat](combat.md) |
| 0x28 | [SetMoney](player.md#setmoney-0x28) | Server → Client | [Player](player.md) |
| 0x29 | [RequestSpawn](player.md#requestspawn-0x29) | Client → Server | [Player](player.md) |
| 0x2A | [SpawnPlayer](player.md#spawnplayer-0x2a) | Server → Client | [Player](player.md) |
| 0x2B | [ApplyAnimation](player.md#applyanimation-0x2b) | Server → Client | [Player](player.md) |
| 0x2C | [ClearAnimations](player.md#clearanimations-0x2c) | Server → Client | [Player](player.md) |
| 0x2D | [SetWalkingStyle](player.md#setwalkingstyle-0x2d) | Server → Client | [Player](player.md) |
| 0x2E | [SetAnimationProgress](player.md#setanimationprogress-0x2e--setanimationspeed-0x2f) | Server → Client | [Player](player.md) |
| 0x2F | [SetAnimationSpeed](player.md#setanimationprogress-0x2e--setanimationspeed-0x2f) | Server → Client | [Player](player.md) |
| 0x30 | [ProjectileCreate](combat.md#projectilecreate-0x30) | Client → Server | [Combat](combat.md) |
| 0x31 | [RemoteProjectileCreate](combat.md#remoteprojectilecreate-0x31) | Server → Client | [Combat](combat.md) |
| 0x32 | [SatchelDetonate](combat.md#satcheldetonate-0x32) | Client → Server | [Combat](combat.md) |
| 0x33 | [RemoteSatchelDetonate](combat.md#remotesatcheldetonate-0x33) | Server → Client | [Combat](combat.md) |
| 0x34 | [StealthKillRequest](combat.md#stealthkillrequest-0x34) | Client → Server | [Combat](combat.md) |
| 0x35 | [RemoteStealthKill](combat.md#remotestealthkill-0x35) | Server → Client | [Combat](combat.md) |
| 0x36 | [VehicleSync](vehicles.md#vehiclesync-0x36) | Server → Client | [Vehicles](vehicles.md) |
| 0x37 | [VehicleEnter](vehicles.md#vehicleenter-0x37) | Client → Server | [Vehicles](vehicles.md) |
| 0x38 | [VehicleExit](vehicles.md#vehicleexit-0x38) | Client → Server | [Vehicles](vehicles.md) |
| 0x39 | [VehicleOccupancy](vehicles.md#vehicleoccupancy-0x39) | Server → Client | [Vehicles](vehicles.md) |
| 0x3A | [VehicleFrame](vehicles.md#vehicleframe-0x3a) | Client → Server | [Vehicles](vehicles.md) |
| 0x3B | [RemoteVehicleFrame](vehicles.md#remotevehicleframe-0x3b) | Server → Client | [Vehicles](vehicles.md) |
| 0x3C | [VehicleSyncer](vehicles.md#vehiclesyncer-0x3c) | Server → Client | [Vehicles](vehicles.md) |
| 0x3D | [VehicleExplode](vehicles.md#vehicleexplode-0x3d) | Client → Server | [Vehicles](vehicles.md) |
| 0x3E | [VehicleDeath](vehicles.md#vehicledeath-0x3e) | Server → Client | [Vehicles](vehicles.md) |
| 0x3F | [VehicleDamage](vehicles.md#vehicledamage-0x3f) | Client → Server | [Vehicles](vehicles.md) |
| 0x40 | [RemoteVehicleDamage](vehicles.md#remotevehicledamage-0x40) | Server → Client | [Vehicles](vehicles.md) |
| 0x41 | [VehicleHealth](vehicles.md#vehiclehealth-0x41) | Server → Client | [Vehicles](vehicles.md) |
| 0x42 | [VehicleParams](vehicles.md#vehicleparams-0x42) | Server → Client | [Vehicles](vehicles.md) |
| 0x43 | [VehicleControl](vehicles.md#vehiclecontrol-0x43) | Client → Server | [Vehicles](vehicles.md) |
| 0x44 | [LethalDamageReport](combat.md#lethaldamagereport-0x44) | Client → Server | [Combat](combat.md) |
| 0x45 | [PlayerStreamOut](player.md#playerstreamout-0x45) | Server → Client | [Player](player.md) |
| 0x46 | [DriveByIntervals](combat.md#drivebyintervals-0x46) | Server → Client | [Combat](combat.md) |
| 0x47 | [VehicleShot](vehicles.md#vehicleshot-0x47) | Client → Server | [Vehicles](vehicles.md) |
| 0x48 | [RemoteVehicleShot](vehicles.md#remotevehicleshot-0x48) | Server → Client | [Vehicles](vehicles.md) |
| 0x49 | [VehicleTow](vehicles.md#vehicletow-0x49) | Client → Server | [Vehicles](vehicles.md) |
| 0x4A | [VehicleTrailer](vehicles.md#vehicletrailer-0x4a) | Server → Client | [Vehicles](vehicles.md) |
| 0x4B | [TrainState](vehicles.md#trainstate-0x4b) | Server → Client | [Vehicles](vehicles.md) |
| 0x4C | [VehicleRemote](vehicles.md#vehicleremote-0x4c) | Server → Client | [Vehicles](vehicles.md) |
| 0x4D | [VehicleRemoteExit](vehicles.md#vehicleremoteexit-0x4d) | Client → Server | [Vehicles](vehicles.md) |
| 0x4E | [VehicleRemoteEnter](vehicles.md#vehicleremoteenter-0x4e) | Client → Server | [Vehicles](vehicles.md) |
| 0x4F | [VehicleWinch](vehicles.md#vehiclewinch-0x4f) | Client → Server | [Vehicles](vehicles.md) |
| 0x50 | [VehicleLift](vehicles.md#vehiclelift-0x50) | Server → Client | [Vehicles](vehicles.md) |
| 0x51 | [GarageDoors](world.md#garagedoors-0x51) | Server → Client | [World](world.md) |
| 0x52 | [VehicleTuning](vehicles.md#vehicletuning-0x52) | Server → Client | [Vehicles](vehicles.md) |
| 0x53 | [VehicleHandling](vehicles.md#vehiclehandling-0x53) | Server → Client | [Vehicles](vehicles.md) |
| 0x54 | [VehicleTransform](vehicles.md#vehicletransform-0x54) | Server → Client | [Vehicles](vehicles.md) |
| 0x55 | [VehicleColors](vehicles.md#vehiclecolors-0x55) | Server → Client | [Vehicles](vehicles.md) |
| 0x56 | [SetFightingStyle](player.md#setfightingstyle-0x56) | Server → Client | [Player](player.md) |
| 0x57 | [SetHeadless](player.md#setheadless-0x57) | Server → Client | [Player](player.md) |
| 0x58 | [SetOnFire](player.md#setonfire-0x58) | Server → Client | [Player](player.md) |
| 0x59 | [SetSpecialAction](player.md#setspecialaction-0x59) | Server → Client | [Player](player.md) |
| 0x5A | [CreateExplosion](combat.md#createexplosion-0x5a) | Server → Client | [Combat](combat.md) |
| 0x5B | [DetonateSatchels](combat.md#detonatesatchels-0x5b) | Server → Client | [Combat](combat.md) |
| 0x5C | [DestroySatchels](combat.md#destroysatchels-0x5c) | Server → Client | [Combat](combat.md) |
| 0x5D | [ScopeChanged](player.md#scopechanged-0x5d) | Server → Client | [Player](player.md) |
| 0x5E | [CreateFire](combat.md#createfire-0x5e) | Server → Client | [Combat](combat.md) |
| 0x5F | [ExtinguishFire](combat.md#extinguishfire-0x5f) | Server → Client | [Combat](combat.md) |
| 0x60 | [WeaponProperties](combat.md#weaponproperties-0x60) | Server → Client | [Combat](combat.md) |
| 0x61 | [UiTheme](ui.md#uitheme-0x61) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x62 | [PlatformKeys](ui.md#platformkeys-0x62) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x63 | [ActionDeclare](ui.md#actiondeclare-0x63) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x64 | [ActionRemove](ui.md#actionremove-0x64) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x65 | [ActionInput](ui.md#actioninput-0x65) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0x66 | [Label3D](world.md#label3d-0x66) | Server → Client | [World](world.md) |
| 0x67 | [Checkpoint](world.md#checkpoint-0x67) | Server → Client | [World](world.md) |
| 0x68 | [Blip](world.md#blip-0x68) | Server → Client | [World](world.md) |
| 0x69 | [DialogShow](ui.md#dialogshow-0x69) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x6A | [DialogHide](ui.md#dialoghide-0x6a) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x6B | [DialogResponse](ui.md#dialogresponse-0x6b) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0x6C | [HudAnnouncement](ui.md#hudannouncement-0x6c) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x6D | [HudCountdown](ui.md#hudcountdown-0x6d) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x6E | [HudStatusLine](ui.md#hudstatusline-0x6e) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x6F | [HudKillFeedAdd](ui.md#hudkillfeedadd-0x6f) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x70 | [HudKillFeedClear](ui.md#hudkillfeedclear-0x70) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x71 | [GangZone](world.md#gangzone-0x71) | Server → Client | [World](world.md) |
| 0x72 | [SetFrozen](player.md#setfrozen-0x72) | Server → Client | [Player](player.md) |
| 0x73 | [SetCamera](player.md#setcamera-0x73) | Server → Client | [Player](player.md) |
| 0x74 | [PlayerNametag](ui.md#playernametag-0x74) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x75 | [PlayerListEntry](ui.md#playerlistentry-0x75) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x76 | [ConnectReject](connection.md#connectreject-0x76) | Server → Client | [Connection](connection.md) |
| 0x77 | [DialogTableRows](ui.md#dialogtablerows-0x77) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x78 | [DialogTable](ui.md#dialogtable-0x78) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x79 | [ActionPrompt](ui.md#actionprompt-0x79) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x7A | [HudProgress](ui.md#hudprogress-0x7a) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x7B | [HudNotificationAdd](ui.md#hudnotificationadd-0x7b) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x7C | [HudNotificationClear](ui.md#hudnotificationclear-0x7c) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x7D | [DialogForm](ui.md#dialogform-0x7d) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x7E | [DialogFormResponse](ui.md#dialogformresponse-0x7e) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0x7F | [MenuItems](ui.md#menuitems-0x7f) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x80 | [MenuShow](ui.md#menushow-0x80) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x81 | [MenuHide](ui.md#menuhide-0x81) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x82 | [MenuInput](ui.md#menuinput-0x82) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0x83 | [OfferShow](ui.md#offershow-0x83) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x84 | [OfferHide](ui.md#offerhide-0x84) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x85 | [OfferResponse](ui.md#offerresponse-0x85) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0x86 | [ObjectiveMarker](ui.md#objectivemarker-0x86) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x87 | [HudGauge](ui.md#hudgauge-0x87) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x88 | [HudSpeedometer](ui.md#hudspeedometer-0x88) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x89 | [PlayerChatBubble](ui.md#playerchatbubble-0x89) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0x8A | [ObjectState](world.md#objectstate-0x8a) | Server → Client | [World](world.md) |
| 0x8C | [ServerKeepalive](connection.md#serverkeepalive-0x8c) | Server → Client | [Connection](connection.md) |
| 0x8D | [EntityEdit](editor.md#entityedit-0x8d) | Client → Server | [Map editing](editor.md) |
| 0x8E | [EditCamera](editor.md#editcamera-0x8e) | Client → Server | [Map editing](editor.md) |
| 0x8F | [EditState](editor.md#editstate-0x8f) | Server → Client | [Map editing](editor.md) |
| 0x90 | [SetVelocity](player.md#setvelocity-0x90) | Server → Client | [Player](player.md) |
| 0x91 | [SetGravity](player.md#setgravity-0x91) | Server → Client | [Player](player.md) |
| 0x92 | [SetDrunkLevel](player.md#setdrunklevel-0x92) | Server → Client | [Player](player.md) |
| 0x93 | [SetPlayerStats](player.md#setplayerstats-0x93) | Server → Client | [Player](player.md) |
| 0x94 | [SetWorldBounds](player.md#setworldbounds-0x94) | Server → Client | [Player](player.md) |
| 0x95 | [ColshapeShape](world.md#colshapeshape-0x95) | Server → Client | [World](world.md) |
| 0x96 | [ResourceFiles](resources.md#resourcefiles-0x96) | Server → Client | [Resource files and views](resources.md) |
| 0x97 | [ResourceRemove](resources.md#resourceremove-0x97) | Server → Client | [Resource files and views](resources.md) |
| 0x98 | [ViewOpen](resources.md#viewopen-0x98) | Server → Client | [Resource files and views](resources.md) |
| 0x99 | [ViewClose](resources.md#viewclose-0x99) | Server → Client | [Resource files and views](resources.md) |
| 0x9A | [ViewData](resources.md#viewdata-0x9a) | Server → Client | [Resource files and views](resources.md) |
| 0x9B | [ViewStatus](resources.md#viewstatus-0x9b) | Client → Server | [Resource files and views](resources.md) |
| 0x9C | [ViewAction](resources.md#viewaction-0x9c) | Client → Server | [Resource files and views](resources.md) |
| 0x9D | [PlayerWaypoint](world.md#playerwaypoint-0x9d) | Client → Server | [World](world.md) |
| 0x9E | [SetWaypoint](world.md#setwaypoint-0x9e) | Server → Client | [World](world.md) |
| 0x9F | [ClientPong](connection.md#clientpong-0x9f) | Client → Server | [Connection](connection.md) |
| 0xA0 | [DamageMultipliers](combat.md#damagemultipliers-0xa0) | Server → Client | [Combat](combat.md) |
| 0xA1 | [AuthAccepted](connection.md#authaccepted-0xa1) | Server → Client | [Connection](connection.md) |
| 0xA2 | [AuthAssertion](connection.md#authassertion-0xa2) | Client → Server | [Connection](connection.md) |
| 0xA3 | [ReliableBundle](#reliable-bundle) | Server → Client | [Protocol](#reliable-bundle) |
| 0xA4 | [PlaySound](player.md#playsound-0xa4) | Server → Client | [Player](player.md) |
| 0xA5 | [AudioStreamPlay](player.md#audiostreamplay-0xa5) | Server → Client | [Player](player.md) |
| 0xA6 | [AudioStreamStop](player.md#audiostreamstop-0xa6) | Server → Client | [Player](player.md) |
| 0xA7 | [GameHud](ui.md#gamehud-0xa7) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0xA8 | [ActorState](world.md#actorstate-0xa8) | Server → Client | [World](world.md) |
| 0xA9 | [VoicePolicy](voice.md#voicepolicy-0xa9) | Server → Client | [Voice](voice.md) |
| 0xAA | [VoiceChannels](voice.md#voicechannels-0xaa) | Server → Client | [Voice](voice.md) |
| 0xAB | [BuildingRemoval](world.md#buildingremoval-0xab) | Server → Client | [World](world.md) |
| 0xAC | [WaterLevel](world.md#waterlevel-0xac) | Server → Client | [World](world.md) |
| 0xAD | [WaterApplied](world.md#waterapplied-0xad) | Client → Server | [World](world.md) |
| 0xAE | [EffectState](world.md#effectstate-0xae) | Server → Client | [World](world.md) |
| 0xAF | [StudioState](editor.md#studiostate-0xaf) | Server → Client | [Map editing](editor.md) |
| 0xB0 | [StudioRows](editor.md#studiorows-0xb0) | Server → Client | [Map editing](editor.md) |
| 0xB1 | [StudioForm](editor.md#studioform-0xb1) | Server → Client | [Map editing](editor.md) |
| 0xB2 | [StudioAnswer](editor.md#studioanswer-0xb2) | Server → Client | [Map editing](editor.md) |
| 0xB3 | [StudioAction](editor.md#studioaction-0xb3) | Client → Server | [Map editing](editor.md) |
| 0xB4 | [ResourceModels](resources.md#resourcemodels-0xb4) | Server → Client | [Resource files and views](resources.md) |
| 0xB5 | [ResourceTextures](resources.md#resourcetextures-0xb5) | Server → Client | [Resource files and views](resources.md) |
| 0xB6 | [ModelDrawDistances](world.md#modeldrawdistances-0xb6) | Server → Client | [World](world.md) |
| 0xB7 | [PlayerClothes](player.md#playerclothes-0xb7) | Server → Client | [Player](player.md) |
| 0xB8 | [ResourceClothes](resources.md#resourceclothes-0xb8) | Server → Client | [Resource files and views](resources.md) |
| 0xB9 | [EntityTextures](world.md#entitytextures-0xb9) | Server → Client | [World](world.md) |
| 0xBA | [ResourceImages](resources.md#resourceimages-0xba) | Server → Client | [Resource files and views](resources.md) |
| 0xBB | [ResourceAnimations](resources.md#resourceanimations-0xbb) | Server → Client | [Resource files and views](resources.md) |
| 0xBC | [AnimationReplacements](world.md#animationreplacements-0xbc) | Server → Client | [World](world.md) |
| 0xBD | [WorldGravity](world.md#worldgravity-0xbd) | Server → Client | [World](world.md) |
| 0xBE | [PlayerListPing](ui.md#playerlistping-0xbe) | Server → Client | [Chat, HUD and dialogs](ui.md) |
| 0xBF | [WorldMarker](world.md#worldmarker-0xbf) | Server → Client | [World](world.md) |
| 0xC0 | [SoundState](player.md#soundstate-0xc0) | Server → Client | [Player](player.md) |
| 0xC1 | [ResourceLooks](resources.md#resourcelooks-0xc1) | Server → Client | [Resource files and views](resources.md) |
| 0xC2 | [ModelHours](world.md#modelhours-0xc2) | Server → Client | [World](world.md) |
| 0xC3 | [ResourceScreens](resources.md#resourcescreens-0xc3) | Server → Client | [Resource files and views](resources.md) |
| 0xC4 | [ScreenData](resources.md#screendata-0xc4) | Server → Client | [Resource files and views](resources.md) |
| 0xC5 | [JoinQueued](connection.md#joinqueued-0xc5) | Server → Client | [Connection](connection.md) |
| 0xC6 | [PlayerListShown](ui.md#playerlistshown-0xc6) | Client → Server | [Chat, HUD and dialogs](ui.md) |
| 0xC7 | [PlayerTraits](player.md#playertraits-0xc7) | Server → Client | [Player](player.md) |
| 0xC8 | [ModelPhysics](world.md#modelphysics-0xc8) | Server → Client | [World](world.md) |
| 0xC9 | [SurfaceProperties](world.md#surfaceproperties-0xc9) | Server → Client | [World](world.md) |
| 0xCA | [ScreenCamera](resources.md#screencamera-0xca) | Server → Client | [Resource files and views](resources.md) |
| 0xCB | [ResourceEffects](resources.md#resourceeffects-0xcb) | Server → Client | [Resource files and views](resources.md) |
| 0xCC | [EffectValues](resources.md#effectvalues-0xcc) | Server → Client | [Resource files and views](resources.md) |
| 0xCD | [EntityEffects](world.md#entityeffects-0xcd) | Server → Client | [World](world.md) |
| 0xCE | [VehicleDirt](vehicles.md#vehicledirt-0xce) | Server → Client | [Vehicles](vehicles.md) |
| 0xD1 | [ActorDamage](combat.md#actordamage-0xd1) | Client → Server | [Combat](combat.md) |
| 0xD2 | [RedirectOffer](connection.md#redirectoffer-0xd2) | Server → Client | [Connection](connection.md) |
| 0xD3 | [RedirectResponse](connection.md#redirectresponse-0xd3) | Client → Server | [Connection](connection.md) |
| 0xD4 | [CreateProjectile](combat.md#createprojectile-0xd4) | Server → Client | [Combat](combat.md) |
| 0xD5 | [WorldWeaponState](world.md#worldweaponstate-0xd5) | Server → Client | [World](world.md) |
| 0xD6 | [VehicleMovingParts](vehicles.md#vehiclemovingparts-0xd6) | Server → Client | [Vehicles](vehicles.md) |
| 0xD7 | [SetDamageProof](player.md#setdamageproof-0xd7) | Server → Client | [Player](player.md) |
| 0xD8 | [SetDisabledControls](player.md#setdisabledcontrols-0xd8) | Server → Client | [Player](player.md) |
| 0xD9 | [SetGhost](player.md#setghost-0xd9) | Server → Client | [Player](player.md) |
| 0xDA | [VehicleGhost](vehicles.md#vehicleghost-0xda) | Server → Client | [Vehicles](vehicles.md) |
| 0xDB | [WeaponGlitches](combat.md#weaponglitches-0xdb) | Server → Client | [Combat](combat.md) |
| 0xDC | [ReloadWeapon](combat.md#reloadweapon-0xdc) | Server → Client | [Combat](combat.md) |
| 0xDD | [WorldProperties](world.md#worldproperties-0xdd) | Server → Client | [World](world.md) |
| 0xDE | [WorldCeilings](world.md#worldceilings-0xde) | Server → Client | [World](world.md) |
| 0xDF | [WorldGameSpeed](world.md#worldgamespeed-0xdf) | Server → Client | [World](world.md) |
| 0xE0 | [TrafficLights](world.md#trafficlights-0xe0) | Server → Client | [World](world.md) |
| 0xE1 | [VehicleGravity](vehicles.md#vehiclegravity-0xe1) | Server → Client | [Vehicles](vehicles.md) |
| 0xFF | [Server query](connection.md#server-query) | Both directions | [Connection](connection.md) |

`0xFF` is outside the revision: the server query keeps its own frozen format, so a launcher of any revision can read it.

## Reliable event lane

Discrete events travel on the reliable event lane ([ADR 0007](../adr/0007-reliable-event-lane.md)); a packet is on the
lane when its layout carries `event_id: u32`. Continuous state (`PlayerSync`, `RemotePlayerSync` and the other frame
packets) stays unreliable and latest-wins and does not use the lane.

Each connection has one stream per direction. All reliable packets of that direction share the stream and are ordered by
its `event_id`. The scheme is Go-Back-N with a cumulative ack: [`ClientAck`](connection.md#clientack-0x0e) acknowledges
the Server → Client stream, [`ServerAck`](connection.md#serverack-0x0f) the Client → Server stream.

- **`event_id`** is a 1-based, monotonic position in the stream and starts again at 1 on every connection. Events
  therefore need no generation tag: every connection has streams of its own, so a reconnect or a reused `player_id`
  stays apart from the previous connection.
- **Receiver.** It delivers only the next expected `event_id`. A duplicate (`< expected`) or an event ahead of a gap
  (`> expected`) is discarded unapplied. Every reliable packet or [bundle](#reliable-bundle) it receives, delivered or
  not, is answered with an ack that carries the highest `event_id` delivered without a gap. Re-acking a duplicate repairs a lost ack; a gap holds the
  ack in place, so the sender resends from the gap.
- **Sender.** It assigns `event_id`, keeps each event until it is acked, and resends an event once its age since the
  last send reaches the RTO. On the Server → Client stream an event is a [bundle](#reliable-bundle) of one packet or
  more. An ack removes every pending event with `event_id <= ack`. There is no per-event give-up; a dead peer is
  removed by the [disconnect](connection.md#disconnect) rules.
- **RTO.** The client uses a fixed 250 ms. The server follows each connection's round trip
  ([ADR 0007](../adr/0007-reliable-event-lane.md)): the smoothed round trip plus four times its variation, kept
  between 250 ms and 2 s, and 250 ms before the first sample. Keepalive answers and acks of events sent only once are
  its samples. While nothing has come from the client since an event's last send, each resend of it by the timeout
  doubles the wait before the next one, up to 2 s ([ADR 0007](../adr/0007-reliable-event-lane.md)).
- **Loss from the acks.** The server also resends without waiting for the RTO
  ([ADR 0007](../adr/0007-reliable-event-lane.md)): two acks in a row that leave the oldest pending event in place
  mark it lost, at most once per round trip; and an ack that covers a resent event marks lost every later event sent
  before that resend, since the receiver dropped them behind the gap.
- **Resend timing on the server.** The server checks for due resends every 100 ms: an event marked lost goes out at
  the next check, and on a link that acks within 250 ms a timed-out event goes out 250–350 ms after its last send. Per connection and check it resends at most 32 due
  bundles, oldest first.
- **No gaps.** A sender that refuses to queue an event does not consume an `event_id` for it, so the stream never has a
  gap.
- **Server queue limits.** With 256 unacked bundles on a connection, the server drops new droppable events (such as
  chat, skills, pickups and wanted level) that need a new bundle instead of queueing them, without disconnecting. Events
  that must not be lost (such as lifecycle edges, satchel detonation and the clock) are still queued up to 512 unacked
  bundles; reaching 512 disconnects the client. The server also disconnects a client whose unacked events have waited
  15 s without an ack moving the queue, even if other packets keep the connection alive.

## Reliable bundle

The reliable packets the server sends one client within one step share an `event_id` while they fit in one datagram:
they form a bundle, which is acked and resent as a whole ([ADR 0007](../adr/0007-reliable-event-lane.md)). A bundle of one
packet is sent as that packet. A bundle of two or more travels as one `ReliableBundle`, Server → Client:

```
[u8  packet_id = 0xA3]
[u32 event_id]         // the bundle's position in the Server → Client stream
[u8  count]            // 2..=255
count × {
  [u16 len]            // 1..; the packet's length
  [len bytes]          // a reliable packet in its own layout, its event_id equal to the bundle's
}
```

Total: 6 bytes plus `2 + len` per packet; the server keeps a bundle within 1175 bytes, one game
datagram ([Connection](connection.md#transport)). Example:
[`reliable_bundle.bin`](../fixtures/protocol/reliable_bundle.bin).

The receiver checks the framing first and drops the bundle whole when `count` is below 2, a `len` is 0, a packet is
itself a `ReliableBundle`, or the lengths do not add up to the datagram exactly. Otherwise the bundle's `event_id` goes
through the lane once and is acked once. A delivered bundle's packets are then handled in order, each as if it had
arrived alone, except that it is not acked by itself and a reliable packet is applied only when its `event_id` equals
the bundle's. The server puts only reliable packets in a bundle.

## Sequence and generation

Continuous state needs protection against reordered datagrams and against a `player_id` that is reused by a new player.
`RemotePlayerSync` carries the subject's `player_token` (its generation) and a `seq`. Tokens come from one server-wide
counter, so they are monotonic: a later generation of any `player_id` has a larger token. Other Server → Client packets
about a player carry its `player_token` too, so a delayed packet cannot resurrect a reused `player_id`.

The receiver keeps per `player_id`:

- `gen`: the `player_token` of the live generation;
- `last_seq`: the last applied `seq` of that generation;
- a tombstone: the `player_token` of the generation that has just left.

Rules:

- **`RemotePlayerSync(id, token, seq)`.** A packet whose token equals the tombstone is dropped: a departed player is not
  resurrected. With a live generation, `token == gen` applies the packet only if `seq` is newer than `last_seq` in
  serial-number arithmetic (the wrapping `u32` difference, read as `i32`, is positive); `token > gen` is a new generation
  (the `id` was reused, possibly with its `PlayerLeave` lost) and is adopted; `token < gen` is a straggler of an earlier
  owner and is dropped. With no live generation the packet is adopted (`gen = token`, `last_seq = seq`).
- **`PlayerLeave(id, token)`.** The receiver removes the remote player only when `token == gen` and ignores the packet
  otherwise. After the removal the tombstone holds that generation, so delayed packets of it are dropped; adopting a new
  generation clears the tombstone.

Because tokens are monotonic, a reordered packet older than the live generation never replaces it. The tombstone covers
only the most recent departed generation: a straggler of an earlier one that arrives while the `id` has no live
generation is adopted, and the next owner's larger token replaces it.

[`PlayerStreamOut`](player.md#playerstreamout-0x45) removes a remote player from view but keeps its generation; the
`last_seq` it carries stops stragglers from showing the player again, and a newer frame shows it again.

## Fixed-point fields

The frames carry most numbers as a whole number of steps: the sender rounds `value × scale` to the nearest integer,
halves away from zero, and saturates it to the field's width; NaN is sent as 0. The receiver takes `steps / scale`.
Every scale but the driving inputs' is a power of two, so a decoded value is exact and encodes back to the same bytes.

| Kind | Field | Scale (steps per unit) | Range |
|---|---|---|---|
| position | `i24` per axis | 1024 per meter | ±8192 m |
| velocity | `i16` | 4096 per unit per physics step | ±8 |
| unit vector, quaternion, lean | `i16` | 32768 | -1..<1 |
| nitro level | `i16` | 32768; a negative value is at least 1 step below 0 | -1..<1 |
| angle, turn speed, flight control | `i16` | 16384 per radian (per 1 of a control) | ±2 |
| jetpack and turret angle, jetpack strafe | `i16` | 8192 per radian (per 1 of strafe) | ±4 |
| health, armor | `u16` | 64 per point; a positive value is at least 1 step | 0..1024 |
| steering and gas input | `i8` | 127 | -1..=1; -128 steps are -1.008 |
| brake input | `u8` | 255 | 0..=1 |
| bicycle pedalling and hop | `u16` | 256 | 0..256 |
| rotor speed | `u16` | 32768 | 0..2 |
| winch rope | `u16` | 65536 | 0..1 |

A **heading** (`turn`) is `u16` in 1/65536 of a full turn (360 degrees or 2π radians), wrapped instead of saturated; the
receiver reads it as `i16`, so it decodes to -180..<180 degrees or -π..<π. The sender wraps first, so a heading of
180 degrees arrives as -180.

## Strict decoding

Both sides decode strictly: a malformed packet is dropped whole, never partially applied.

- **Exact length.** A packet must be exactly as long as its layout: a fixed-size packet exactly its size, a packet with a
  variable part exactly the length its count and length fields give. A short packet or one with trailing bytes is
  dropped.
- **Frames.** A frame ([`PlayerSync`](player.md#playersync-0x03), [`RemotePlayerSync`](player.md#remoteplayersync-0x04),
  [`VehicleFrame`](vehicles.md#vehicleframe-0x3a), [`RemoteVehicleFrame`](vehicles.md#remotevehicleframe-0x3b)) is as
  long as its flags and block mask make it; a flag or mask bit outside the defined ones, or a non-finite `f32` field
  (a vehicle's `health` and `rail`), drops it. Its other fields are [fixed point](#fixed-point-fields) and cannot be
  NaN or infinite. Other packets state their float checks in their own sections.
- **Booleans.** A boolean field is one byte, `0` or `1`; any other value drops the packet.
- **Server values.** A client drops a server packet whose values are outside the bounds the server holds them to, so a
  hostile or broken server cannot hand its game a value the game was never given: positions within the world (|x|, |y|
  <= 6650, z in `-200..=4000`) in frames, spawns, teleports and shown vehicles; a relayed velocity within its cap (5
  units per step for a player, and 1 per step of turn for a vehicle) and a relayed camera direction of unit length or
  zero; a relayed vehicle's driving inputs within the bounds of [`VehicleFrame`](vehicles.md#vehicleframe-0x3a); the
  vehicle models the server spawns (`400..=611` but the carriages 569, 570 and 590), colors up to 127, health within
  ±100000 in a frame or snapshot and `0..=100000` in `VehicleHealth`, and the damage states in range; weather and time
  of day in `ServerHello` as in `SetWeather` and `SetTime`; a projectile only of a weapon that launches one, at most 5
  units per step fast; animation names of printable ASCII without spaces and a positive blend; a vehicle or object never
  towed by, lifted by or attached to itself. A seat past the model's seats and remote control of a model other than an
  RC vehicle are not applied.
- **Server state limits.** A client keeps no more of each kind than an honest server shows it, and drops a packet that
  would show one more: a player id at `MAX_PLAYERS` or above; past 1000 vehicles, 620 pickups, 12000 objects, 100 actors,
  256 3D text labels, 100 blips, 32 objective markers, 16 checkpoints and 44 world markers at once. A voice frame in a channel comes only
  from a player id and only in one of the channels of the last
  [`VoiceChannels`](voice.md#voicechannels-0xaa). A relayed vehicle frame counts only for a vehicle shown: one that
  comes before its vehicle's show is dropped, and the show carries the state. The client builds what it is shown a few
  at a time per frame, so a burst of new players, vehicles or pickups spreads over the next frames.
- **Dropped reliable packets.** A known packet of the reliable lane that the client drops still takes its place in the
  stream: the client acks its `event_id` as if it had been delivered, and the events after it go on.
- **Unknown or empty.** An unknown `packet_id` or an empty datagram is dropped. A revision mismatch is refused at the
  handshake, as described above.
