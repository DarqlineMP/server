# Sounds

Pass a sound ID from the tables below to [`Player:play_sound`](../../resources/.types/dlmp.lua#Player:play_sound).
An unsupported ID returns `nil, err`.

## Interface sounds

Played at full volume wherever the player is; a position is ignored.

| Id | Sound |
|---:|---|
| 1052 | Weapon bought |
| 1053 | Weapon purchase refused |
| 1054 | Shop purchase (the same sound as 1052) |
| 1055 | Shop purchase refused (the same sound as 1053) |
| 1056 | Race countdown |
| 1057 | Race start |
| 1058 | Mission part complete |
| 1083 | Roulette: chips added |
| 1084 | Roulette: chips removed |
| 1085 | Roulette: no cash |
| 1133 | Car mod bought |
| 1134 | Car resprayed |
| 1137 | Checkpoint, amber (1138 at another pitch) |
| 1138 | Checkpoint, green (the same sound as 1058) |
| 1139 | Checkpoint, red (1138 at another pitch) |
| 1149 | Property purchased (the same sound as 1058) |
| 1150 | Pickup collected |

## World sounds

With a position, the sound comes from that point in the world; without one it plays at full volume. A world sound is
silent until the game has loaded the sound bank it belongs to.

| Id | Sound |
|---:|---|
| 1002 | Ceiling vent landing |
| 1009 | Bonnet dent |
| 1027 | Wheel of fortune clacker |
| 1039 | Parachute opening |
| 1095 | Bike packer clunk |
| 1100, 1101 | Mesh gate |
| 1130 | Punch hitting a person |
| 1131 | Gun hitting a surface |
| 1132 | Camera shot |
| 1135 | Baseball bat hitting a person |
| 1136 | Stamp on a person |
| 1140 | Car smashing into a car |
| 1141 | Car smashing into a gate |
| 1145 | Restaurant tray collision |
| 1147 | Car horn |
| 1148 | Magnet picking up a vehicle |
| 1190 | Video poker machine |

## Music tracks

Only one track can play at a time. Use a start ID to play a track. Any stop ID stops the current track.
Playback also ends when the player disconnects. The client ignores position arguments for these sounds.

| Start | Stop | Track |
|---:|---:|---|
| 1062 | 1063 | Arcade game "Go Go Space Monkey" |
| 1068 | 1069 | Arcade game "Duality" |
| 1076 | 1077 | Arcade game "Let's Get Ready to Bumblebee" |
| 1097 | 1098 | Award |
| 1142 | 1143 | Betting shop |
| 1181 | 1182 | Arcade game "They Crawled from Uranus" |
| 1183 | 1184 | Driving school award |
| 1185 | 1186 | Bike school award |
| 1187 | 1188 | Pilot school award |
