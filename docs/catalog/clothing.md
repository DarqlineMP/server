# Clothing

The clothing items of the player character (skin 0) that [`Player:wear_clothes`](../../resources/.types/dlmp.lua#Player:wear_clothes)
and [`Actor:wear_clothes`](../../resources/.types/dlmp.lua#Actor:wear_clothes) accept, by body slot. Each item is named
by its look, as the game names it, and goes in its own slot. A resource adds items of its own
([Clothing items](../scripting/resources.md#clothing-items)), named `<resource>.<item>`.

The default outfit is `vest`, `player_face`, `jeansdenim` and `sneakerbincblk`; the other slots hold nothing.
[`Player:remove_clothes`](../../resources/.types/dlmp.lua#Player:remove_clothes) gives a slot back its default.

- `player_torso`, `player_legs` and `foot` are the bare body.
- Some items of a costume dress the whole body in it, as the game does: `gimpleg` puts on the rest of its suit.
- The game fits the necklace and the watch to the top, and tucks trousers into boots.

## `torso`

`player_torso`, `vestblack`, `vest`, `tshirt2horiz`, `tshirtwhite`, `tshirtilovels`, `tshirtblunts`, `shirtbplaid`,
`shirtbcheck`, `field`, `tshirterisyell`, `tshirterisorn`, `trackytop2eris`, `bbjackrim`, `bballjackrstar`,
`baskballdrib`, `baskballrim`, `sixtyniners`, `bandits`, `tshirtprored`, `tshirtproblk`, `trackytop1pro`,
`hockeytop`, `tshirtheatwht`, `tshirtbobomonk`, `tshirtbobored`, `tshirtbase5`, `tshirtsuburb`, `hoodyamerc`,
`hoodyabase5`, `hoodyarockstar`, `wcoatblue`, `coach`, `coachsemi`, `sweatrstar`, `hoodyablue`, `hoodyablack`,
`hoodyagreen`, `sleevtbrown`, `shirtablue`, `shirtayellow`, `shirtagrey`, `shirtbgang`, `tshirtzipcrm`,
`tshirtzipgry`, `denimfade`, `bowling`, `hoodjackbeige`, `baskballloc`, `tshirtlocgrey`, `tshirtmaddgrey`,
`tshirtmaddgrn`, `suit1grey`, `suit1blk`, `leather`, `painter`, `hawaiiwht`, `hawaiired`, `suit1red`, `suit1blue`,
`suit1yellow`, `suit2grn`, `tuxedo`, `suit1gang`, `letter`, `valet`, `croupier`, `medic`

## `hair`

`player_face`, `hairblond`, `hairred`, `hairblue`, `hairgreen`, `hairpink`, `bald`, `baldbeard`, `baldtash`,
`baldgoatee`, `highfade`, `highafro`, `wedge`, `slope`, `jhericurl`, `cornrows`, `cornrowsb`, `tramline`,
`groovecut`, `mohawk`, `mohawkblond`, `mohawkpink`, `mohawkbeard`, `afro`, `afrotash`, `afrobeard`, `afroblond`,
`flattop`, `elvishair`, `beard`, `tash`, `goatee`, `afrogoatee`, `balaclava`

## `legs`

`player_legs`, `worktrcamogrn`, `worktrcamogry`, `worktrgrey`, `worktrkhaki`, `tracktr`, `tracktreris`, `jeansdenim`,
`legsblack`, `legsheart`, `biegetr`, `tracktrpro`, `tracktrwhstr`, `tracktrblue`, `tracktrgang`, `bbshortwht`,
`boxshort`, `bbshortred`, `shellsuittr`, `shortsgrey`, `shortskhaki`, `chongergrey`, `chongergang`, `chongerred`,
`chongerblue`, `shortsgang`, `denimsgang`, `denimsred`, `chinosbiege`, `chinoskhaki`, `cutoffchinos`,
`cutoffchinosblue`, `chinosblack`, `chinosblue`, `leathertr`, `leathertrchaps`, `suit1trgrey`, `suit1trblk`,
`cutoffdenims`, `suit1trred`, `suit1trblue`, `suit1tryellow`, `suit1trgreen`, `suit1trgang`, `gimpleg`, `countrytr`,
`policetr`, `pimptr`, `garageleg`, `medictr`

## `shoes`

`foot`, `cowboyboot2`, `bask2semi`, `bask1eris`, `sneakerbincgang`, `sneakerbincblu`, `sneakerbincblk`, `sandal`,
`sandalsock`, `flipflop`, `hitop`, `convproblk`, `convproblu`, `convprogrn`, `sneakerprored`, `sneakerproblu`,
`sneakerprowht`, `bask1prowht`, `bask1problk`, `boxingshoe`, `convheatblk`, `convheatred`, `convheatorn`,
`sneakerheatwht`, `sneakerheatgry`, `sneakerheatblk`, `bask2heatwht`, `bask2heatband`, `timbergrey`, `timberred`,
`timberfawn`, `timberhike`, `cowboyboot`, `biker`, `snakeskin`, `shoedressblk`, `shoedressbrn`, `shoespatz`

## `tattoo_left_upper_arm`

`4weed`, `4rip`, `4spider`

## `tattoo_left_lower_arm`

`5gun`, `5cross`, `5cross2`, `5cross3`

## `tattoo_right_upper_arm`

`6aztec`, `6crown`, `6clown`, `6africa`

## `tattoo_right_lower_arm`

`7cross`, `7cross2`, `7cross3`, `7mary`

## `tattoo_back`

`8sa`, `8sa2`, `8sa3`, `8westside`, `8santos`, `8poker`, `8gun`

## `tattoo_left_chest`

`9crown`, `9gun`, `9gun2`, `9homeboy`, `9bullet`, `9rasta`

## `tattoo_right_chest`

`10ls`, `10ls2`, `10ls3`, `10ls4`, `10ls5`, `10og`, `10weed`

## `tattoo_stomach`

`11grove`, `11grove2`, `11grove3`, `11dice`, `11dice2`, `11jail`, `11godsgift`

## `tattoo_lower_back`

`12angels`, `12mayabird`, `12dagger`, `12bandit`, `12cross7`, `12mayaface`

## `necklace`

`necksaints`, `necksilver`, `neckgold`, `neckropes`, `neckropeg`

## `watch`

`watchpink`, `watchyellow`, `watchpro`, `watchpro2`, `watchsub1`, `watchsub2`, `watchzip1`, `watchzip2`, `watchgno`,
`watchgno2`, `watchcro`, `watchcro2`

## `glasses`

`groucho`, `zorro`, `eyepatch`, `glasses01`, `glasses04`, `bandred3`, `bandblue3`, `bandgang3`, `bandblack3`,
`glasses01dark`, `glasses04dark`, `glasses03`, `glasses03red`, `glasses03blue`, `glasses03dark`

## `hat`

`bandred`, `bandblue`, `bandgang`, `bandblack`, `bandred2`, `bandblue2`, `bandblack2`, `bandgang2`, `capknitgrn`,
`captruck`, `cowboy`, `hattiger`, `helmet`, `moto`, `boxingcap`, `hockey`, `capgang`, `capgangback`, `capgangside`,
`capgangover`, `capgangup`, `bikerhelmet`, `capred`, `capredback`, `capredside`, `capredover`, `capredup`, `capblue`,
`capblueback`, `capblueside`, `capblueover`, `capblueup`, `skullyblk`, `skullygrn`, `hatmancblk`, `hatmancplaid`,
`capzip`, `capzipback`, `capzipside`, `capzipover`, `capzipup`, `beretred`, `beretblk`, `capblk`, `capblkback`,
`capblkside`, `capblkover`, `capblkup`, `trilbydrk`, `trilbylght`, `bowler`, `bowlerred`, `bowlerblue`,
`bowleryellow`, `boater`, `bowlergang`, `boaterblk`
