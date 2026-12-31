---
outline: 2
---

# Animations

[`Player:apply_animation`](../../resources/.types/dlmp.lua#Player:apply_animation) plays an animation by its block,
`lib`, and its `name`; neither is case-sensitive. An unknown name plays nothing. A resource's own blocks are
`"<resource>.<block>"` ([Character animations](../scripting/resources.md#character-animations)). Click an entry to copy
both:

```lua
player:apply_animation({ lib = "DANCING", name = "DAN_LOOP_A", looped = true })
```

Browse selected animations by category below. Each preview shows one cycle or the first four seconds,
whichever is shorter. [All animations](#all-animations) lists every animation by block.
Underlined names have previews.

## Dancing

<Catalog kind="animation" group="Dancing" />

## Gestures and talk

<Catalog kind="animation" group="Gestures and talk" />

## Sitting and lying

<Catalog kind="animation" group="Sitting and lying" />

## Standing, leaning and smoking

<Catalog kind="animation" group="Standing, leaning and smoking" />

## Actions

<Catalog kind="animation" group="Actions" />

## Sports

<Catalog kind="animation" group="Sports" />

## Fighting

<Catalog kind="animation" group="Fighting" />

## Weapons

<Catalog kind="animation" group="Weapons" />

## Falls and deaths

<Catalog kind="animation" group="Falls and deaths" />

## All animations

<AnimationList />
