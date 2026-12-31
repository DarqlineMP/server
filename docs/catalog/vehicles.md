# Vehicles

Pass a model ID to [`dlmp.create_vehicle`](../../resources/.types/dlmp.lua#dlmp.create_vehicle).
Search by vehicle name or model filename, such as `landstal`.
[`dlmp.vehicle_model_info`](../../resources/.types/dlmp.lua#dlmp.vehicle_model_info) returns the name, vehicle
type and seating information. Use [`dlmp.find_vehicle_model`](../../resources/.types/dlmp.lua#dlmp.find_vehicle_model)
to look up a model by name.

Each preview uses the model's first color pair. To change it, set `color1` and `color2` or call
[`dlmp.set_vehicle_colors`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_colors).

Some models have optional parts, such as signs on a van or bags on a golf cart.
[`dlmp.vehicle_extras`](../../resources/.types/dlmp.lua#dlmp.vehicle_extras) returns the number of available extras.
All players see the same combination of up to two extras. The server selects them randomly according to the model's
rules unless you specify `variant` or call [`dlmp.set_vehicle_variant`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_variant).

<Catalog kind="vehicle" />
