# Scenarios without code

Build the demo heist in Studio. Enter the yard to open the gate, spawn a getaway car, and start a 90-second countdown.
Reach the drop checkpoint before time runs out. Leaving the area ends the run.

## Open Studio

Move your player outdoors near the spot you want to use. Run these commands in the server console, replacing `0`
with your player ID:

```text
resource start map_editor
editor 0 heist
```

Set **Interior** to `0` for this map. Hold the right mouse button to look around and fly with W, A, S, and D.
**Save** (Ctrl+S by default) writes `map_editor/maps/heist.toml`. Studio offers to recover a newer autosave when
you reopen the map.

![Studio with Gate opens selected and dashed lines from the yard to the gate, car, and bag](./images/scenario-studio.webp)

## Set up the map

Click a card in **Library**, then click in the world to place it. Set **Name** in **Selection** so you can find
each entity when you build a rule.

| Name | Library | Selection |
|---|---|---|
| Gate | Objects, model 980 | — |
| Yard | Logic → Colshape: sphere | Radius 4 |
| Area | Logic → Colshape: sphere | Radius 300 |
| Getaway car | Vehicles, model 560 | Set **Appears** to **by a rule** |
| Bag | Objects, model 1550 | Set **Appears** to **by a rule** |
| Drop | Logic → Checkpoint | Radius 5 |
| Start | Logic → Spawn point | — |

Put **Yard** just in front of the gate and park the car behind it. Place **Start** outside Yard. Make sure Start,
Yard, and Drop are all inside **Area**. The rule spawns the car and uses the bag's model for the object the player
wears. You can place the bag template anywhere.

In **Library → Logic**, add a **Variable** and a **Timer**.

- Name the variable `gate_open`. Set **For** to **Everyone**, **Holds** to **A flag**, and **Starts as** to `false`.
- Name the timer `escape`. Set **For** to **Each player** and enter `Escape` in **On the HUD**.

## Build the rules

In **Library → Logic**, click **Rule**. In **Selection**, choose the event under **When**, add conditions under
**If**, and list the actions under **Do**. The rule runs **Do** in order if every condition is true. If a condition
is false, it runs **Else** instead.

To fill in a reference, click **Pick** and select the entity in the world or in **Scene**. To pick a variable or
timer, find its row in **Scene → Logic**. The arrow next to a reference opens the item it points to.

### Open the gate

Name the rule **Gate opens**. Under **When**, choose **Player enters a colshape** and pick **Yard**. Under **If**,
click **Add a condition**, choose **A variable**, and set it to `gate_open` **is** `false`.

Under **Do**, click **Add an action** for each of these steps. Keep them in this order.

1. **Move an object**. Pick **Gate** and set **Motion** to **To**. Use the gate's current X and Y, subtract 6 from its
   Z, and set **Time, ms** to `2500`.
2. **Spawn an entity**. Pick **Getaway car**.
3. **Put an object on a bone**. Pick **Bag** and choose `spine`. Set the Y offset to `-0.2` and the Y rotation to `90`.
   Studio previews the bag on your character as you adjust it.
4. **Start a timer**. Pick `escape` and set **Seconds** to `90`.
5. **Give a checkpoint**. Pick **Drop**.
6. **Show a message**. Enter `The gate is open`.
7. **Set a variable**. Pick `gate_open` and set it to `true`.

If an action fails, the rule stops there. Setting `gate_open` last lets the player retry by entering Yard again.
The gate moves to a fixed position, so each retry uses the same destination.

### End the heist

Add three more rules. Leave **If** empty for each one.

| Rule | When | Pick | Do |
|---|---|---|---|
| Drop | Player enters a checkpoint | Drop | Succeed |
| Out of bounds | Player leaves a colshape | Area | Fail |
| Too slow | A timer ends | `escape` | Fail |

Use the arrows on a block to reorder it, or click its title to collapse it. The arrows on the **Rule N of M** block
move the whole rule. Rules that respond to the same event run in the order shown in **Scene**.

## Test the map

Set **Play from** to **Spawn** and click **Play** (Ctrl+P by default). Studio runs a copy of the current map,
including unsaved edits. Choose **Camera** to start on the ground below the editor camera.

Enter Yard and reach Drop to test a win. In a separate run, leave Area or wait for the countdown to expire.

- Type `/restart` in chat (or press Ctrl+R by default) to try again from the same spot.
- Type `/stop` in chat or press the Play key again to return to Studio. When you stop or the scenario ends, Studio
  restores your camera, position, health, armor, and weapons.

Open **Scene → Logic → Last run** to see which rules ran, which conditions were false, and which actions failed.
Select an entry and click **Go** to open its rule. The log keeps up to 200 entries, including the outcome, and reports
how many older entries it dropped. If a rule is marked **broken**, open it to see which reference or block needs fixing.

![Last run shows that Gate opens passed its conditions and ran seven actions](./images/scenario-last-run.webp)

## Try Any of and Else

To make the getaway car matter, add a flag named `allow_on_foot`. Set **For** to **Everyone** and **Starts as** to
`false`. Edit the existing **Drop** rule. Use **Add an OR condition** to put these two conditions under **Any of**:

- **Player is in a vehicle**, with **Getaway car** selected.
- **A variable**, with `allow_on_foot` **is** `true`.

Keep **Succeed** under **Do**. Under **Else**, add **Show a message** with `Bring the getaway car`. Try reaching Drop
on foot and in the car in separate runs. The checkpoint disappears when you enter it, so restart after trying the
on-foot route. Set **Starts as** to `true` for `allow_on_foot` to test the second way to win.

If you also add conditions under **If**, all of them must pass along with at least one in **Any of**. A condition
that's false can lead to **Else**. An error stops the rule where it occurs.

![A checkpoint rule with the Any of group on the left and the Do and Else branches on the right](./images/scenario-any-of-else.webp)

## Run it in a game mode

Save the map, then copy `heist.toml` to the `maps/` folder of the resource that will run it. The demo uses
`demo/maps/heist.toml` and starts each run in a separate world from the hub's **Activities** menu.

<<< @/../resources/demo/heist.lua#heist-start

The mode loads the map with `dlmp.load_map`, starts its rules with `map:start_scenario()`, and adds the player with
`scenario:join(player)`. The mode handles rewards and where the player goes next. Call `map:unload()` to stop the
scenario and clean up its entities. The full API and rule format are in [Maps and scenarios](../scripting/maps.md).
