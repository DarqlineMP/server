# Vehicles

The vehicle models [`dlmp.create_vehicle`](../../resources/.types/dlmp.lua#dlmp.create_vehicle) accepts as `model`,
with the name of each. The filter also matches the name of the model's file, such as `landstal`.

A vehicle is shown in the first color pair of its model; set another with `color1` and `color2` or
[`dlmp.set_vehicle_colors`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_colors).

Some models have extras, alternative parts of the body such as a van's signs or a golf cart's bags
([`dlmp.vehicle_extras`](../../resources/.types/dlmp.lua#dlmp.vehicle_extras) counts them). A vehicle shows at most two,
the same on every client: picked at random by the model's rules unless `variant` or
[`dlmp.set_vehicle_variant`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_variant) gives them.

<Catalog kind="vehicle" />
