//! Effects of resources (ADR 0107): each run's effects hold numbers, announced in `ResourceEffects` with the texture of a
//! game model each draws on; where a script's changes have taken an effect's values is kept and sent to every client
//! that does not have it, whenever its reliable lane has room. See docs/protocol/resources.md §ResourceEffects,
//! §EffectValues.

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    EFFECT_VALUE_FIELDS, EffectOverlay, EffectValues, MAX_RUNNING_RESOURCE_EFFECTS, RESOURCE_EFFECTS_BODY_LEN,
    ResourceEffectEntry, put_resource_effect_entry, resource_effect_entry_len,
};
use entity_textures::SurfaceLayer;

// Queue room the values of effects leave free: a fade must not hold up the chat line or the teleport behind it.
const EFFECT_QUEUE_RESERVE: usize = 32;

// The place of `scroll` among the values: a scroll's speed steps to a new one at once.
const SCROLL_FIELD: usize = 4;

/// An effect of a running resource, the number it holds and what it declares.
pub(crate) struct ResourceEffect {
    pub(crate) resource: String,
    pub(crate) name: String,
    pub(crate) number: u16,
    pub(crate) properties: u8,
    pub(crate) declared: EffectValues,
}

/// Where a script's changes have taken an effect's values: each value moves from `from` to `to` over its `duration_ms`
/// from its `at`, so a change of one value leaves the move of another under way. `rev` is unique to the last change,
/// `moves` holds the `rev` of the change that started each value's move, 0 for a value no change moved.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EffectMove {
    from: EffectValues,
    to: EffectValues,
    at: [Instant; EFFECT_VALUE_FIELDS],
    duration_ms: [u32; EFFECT_VALUE_FIELDS],
    moves: [u32; EFFECT_VALUE_FIELDS],
    rev: u32,
}

impl EffectMove {
    // The values the move has reached at `now`, and what is left of each value's move.
    fn reached(&self, now: Instant) -> (EffectValues, [u32; EFFECT_VALUE_FIELDS]) {
        let mut share = [1.0; EFFECT_VALUE_FIELDS];
        let mut left = [0; EFFECT_VALUE_FIELDS];
        for field in 0..EFFECT_VALUE_FIELDS {
            let elapsed = now.saturating_duration_since(self.at[field]).as_millis();
            let duration = u128::from(self.duration_ms[field]);
            if elapsed < duration {
                // Below `duration_ms`, a u32.
                left[field] = (duration - elapsed) as u32;
                share[field] = elapsed as f64 / duration as f64;
            }
        }
        (mixed(&self.from, &self.to, share), left)
    }
}

// `from` moved toward `to` by each value's share of its move. A value stays between its two ends, so it keeps the range
// a client checks.
fn mixed(from: &EffectValues, to: &EffectValues, share: [f64; EFFECT_VALUE_FIELDS]) -> EffectValues {
    fn mix<const N: usize>(a: [f32; N], b: [f32; N], t: f64) -> [f32; N] {
        std::array::from_fn(|i| {
            let v = f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * t;
            (v as f32).clamp(a[i].min(b[i]), a[i].max(b[i]))
        })
    }
    let [glow_strength] = mix([from.glow_strength], [to.glow_strength], share[2]);
    let [opacity] = mix([from.opacity], [to.opacity], share[3]);
    let [uv_scale] = mix([from.uv_scale], [to.uv_scale], share[5]);
    EffectValues {
        tint: mix(from.tint, to.tint, share[0]),
        glow: mix(from.glow, to.glow, share[1]),
        glow_strength,
        opacity,
        scroll: mix(from.scroll, to.scroll, share[SCROLL_FIELD]),
        uv_scale,
        uv_offset: mix(from.uv_offset, to.uv_offset, share[6]),
    }
}

// Puts value `field` of `values` in `into`.
fn take_field(into: &mut EffectValues, values: &EffectValues, field: usize) {
    match field {
        0 => into.tint = values.tint,
        1 => into.glow = values.glow,
        2 => into.glow_strength = values.glow_strength,
        3 => into.opacity = values.opacity,
        SCROLL_FIELD => into.scroll = values.scroll,
        5 => into.uv_scale = values.uv_scale,
        _ => into.uv_offset = values.uv_offset,
    }
}

// One `ResourceEffects` worth of entries.
pub(super) struct EffectsPart {
    first: u16,
    count: u8,
    entries: Box<[u8; RESOURCE_EFFECTS_BODY_LEN]>,
}

impl Roster {
    /// The number effect `effect` of the running resource `resource` holds.
    pub(crate) fn resource_effect(&self, resource: &str, effect: &str) -> Option<u16> {
        self.resource_effects
            .iter()
            .find(|e| e.resource == resource && e.name == effect)
            .map(|e| e.number)
    }

    /// The (resource, effect) names of the running effect that holds `number`.
    pub(crate) fn resource_effect_name(&self, number: u16) -> Option<(&str, &str)> {
        self.resource_effects
            .iter()
            .find(|e| e.number == number)
            .map(|e| (e.resource.as_str(), e.name.as_str()))
    }

    /// The properties the running effect `number` declares and the values a script last moved it to.
    pub(crate) fn effect_values(&self, number: u16) -> Option<(u8, EffectValues)> {
        let effect = self.resource_effects.iter().find(|e| e.number == number)?;
        let values = self.effect_moves.get(&number).map_or(effect.declared, |m| m.to);
        Some((effect.properties, values))
    }

    // Whether the effects of `res` fit beside those of the other running resources.
    pub(super) fn resource_effects_fit(&self, res: &ClientResource) -> bool {
        let others = self.resource_effects.iter().filter(|e| e.resource != res.name).count();
        others + res.effects.len() <= MAX_RUNNING_RESOURCE_EFFECTS
    }

    // Gives the effects of `res` numbers no effect held before, as `number_resource_images` does for images: a client
    // that still has a set naming an effect of a stopped run does not draw another run's effect by it.
    pub(super) fn number_resource_effects(&mut self, res: &ClientResource) {
        for effect in &res.effects {
            let mut number = self.next_effect;
            while number == 0 || self.resource_effects.iter().any(|e| e.number == number) {
                number = number.wrapping_add(1);
            }
            self.next_effect = number.wrapping_add(1);
            self.resource_effects.push(ResourceEffect {
                resource: res.name.clone(),
                name: effect.name.clone(),
                number,
                properties: effect.properties,
                declared: effect.values,
            });
        }
    }

    // The effects of the running resource `resource` go: off every entity, whichever resource set them, with their
    // values and every client's record of them. The run's `ResourceRemove` takes them off the clients.
    pub(super) fn release_resource_effects(&mut self, resource: &str) {
        let numbers: HashSet<u16> = self
            .resource_effects
            .iter()
            .filter(|e| e.resource == resource)
            .map(|e| e.number)
            .collect();
        self.remove_entity_surfaces(SurfaceLayer::Effects, &numbers);
        self.effect_moves.retain(|number, _| !numbers.contains(number));
        for c in self.clients.values_mut() {
            c.sent_effect_values.retain(|number, _| !numbers.contains(number));
        }
        self.resource_effects.retain(|e| e.resource != resource);
    }

    // The run's `ResourceEffects` parts, after its images, each as full as its body takes: none for a run without
    // effects. Each effect goes with the values its moves have reached, so a new connection draws what the others draw
    // before its `EffectValues` arrive.
    pub(super) fn effects_parts(&self, res: &ClientResource) -> Vec<EffectsPart> {
        let mut parts: Vec<EffectsPart> = Vec::new();
        let mut body: Vec<u8> = Vec::with_capacity(RESOURCE_EFFECTS_BODY_LEN);
        let mut first = 0;
        let close = |parts: &mut Vec<EffectsPart>, body: &mut Vec<u8>, first: usize, count: usize| {
            let mut entries = Box::new([0u8; RESOURCE_EFFECTS_BODY_LEN]);
            entries[..body.len()].copy_from_slice(body);
            body.clear();
            // <= MAX_RESOURCE_EFFECTS, checked by the manifest; a part holds at most 1088 / 62 entries.
            parts.push(EffectsPart {
                first: first as u16,
                count: count as u8,
                entries,
            });
        };
        for (i, e) in res.effects.iter().enumerate() {
            let (model, texture) = e.target.as_ref().map_or((0, ""), |(m, t)| (*m, t.as_str()));
            if body.len() + resource_effect_entry_len(texture, e.overlay.is_some()) > RESOURCE_EFFECTS_BODY_LEN {
                close(&mut parts, &mut body, first, i - first);
                first = i;
            }
            let effect = self.resource_effect(&res.name, &e.name).expect("numbered when added");
            // The manifest names an image of the run, numbered with its effects.
            let overlay = e.overlay.as_ref().map(|o| EffectOverlay {
                image: self.resource_image(&res.name, &o.image).expect("numbered when added"),
                rect: o.rect,
                tint: o.tint,
            });
            let entry = ResourceEffectEntry {
                effect,
                model,
                texture: texture.to_string(),
                properties: e.properties,
                values: self
                    .effect_moves
                    .get(&effect)
                    .map_or(e.values, |m| m.reached(self.now).0),
                overlay,
            };
            put_resource_effect_entry(&mut body, &entry);
        }
        if !body.is_empty() {
            close(&mut parts, &mut body, first, res.effects.len() - first);
        }
        parts
    }

    pub(super) fn enqueue_effects(
        c: &mut Client,
        addr: SocketAddr,
        res: &ClientResource,
        parts: &[EffectsPart],
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        for part in parts {
            let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceEffects {
                event_id,
                name: super::views::name_field(&res.name),
                generation: res.generation,
                // <= MAX_RESOURCE_EFFECTS, checked by the manifest.
                total: res.effects.len() as u16,
                first: part.first,
                count: part.count,
                entries: part.entries.clone(),
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
    }

    /// Moves each value `moved` marks of the running effect `number` from where it is to its value in `values` over
    /// `duration_ms`, a scroll at once; the other values keep their moves. Sends the effect's values to every client
    /// whose lane has room now; the others get them later (`reconcile_effect_values`).
    pub(crate) fn set_effect_values(
        &mut self,
        number: u16,
        values: EffectValues,
        moved: [bool; EFFECT_VALUE_FIELDS],
        duration_ms: u32,
    ) -> Vec<Send> {
        let Some(declared) = self
            .resource_effects
            .iter()
            .find(|e| e.number == number)
            .map(|e| e.declared)
        else {
            return Vec::new();
        };
        let now = self.now;
        let mut m = self.effect_moves.get(&number).copied().unwrap_or(EffectMove {
            from: declared,
            to: declared,
            at: [now; EFFECT_VALUE_FIELDS],
            duration_ms: [0; EFFECT_VALUE_FIELDS],
            moves: [0; EFFECT_VALUE_FIELDS],
            rev: 0,
        });
        self.effect_rev = self.effect_rev.wrapping_add(1).max(1);
        let (reached, _) = m.reached(now);
        for field in (0..EFFECT_VALUE_FIELDS).filter(|&field| moved[field]) {
            take_field(&mut m.from, &reached, field);
            take_field(&mut m.to, &values, field);
            m.at[field] = now;
            m.duration_ms[field] = if field == SCROLL_FIELD { 0 } else { duration_ms };
            m.moves[field] = self.effect_rev;
        }
        m.rev = self.effect_rev;
        self.effect_moves.insert(number, m);
        let mut out = Vec::new();
        self.reconcile_effect_values(now, &mut out);
        out
    }

    /// Sends each client the values of every effect whose latest change it does not have while its lane keeps
    /// `EFFECT_QUEUE_RESERVE` free, the oldest change first; the rest waits for a later pass. The values go as the moves
    /// have reached them when sent, with what is left of each move, so a client that gets them late draws what the
    /// others draw. A client that had a whole pass since the last change is passed over.
    pub(super) fn reconcile_effect_values(&mut self, now: Instant, out: &mut Vec<Send>) {
        let latest = self.effect_rev;
        let changes = &self.effect_moves;
        for (&addr, c) in self.clients.iter_mut() {
            if c.effects_seen == Some(latest) {
                continue;
            }
            let mut waiting: Vec<(u16, &EffectMove)> = changes
                .iter()
                .filter(|(number, change)| c.sent_effect_values.get(number) != Some(&change.rev))
                .map(|(&number, change)| (number, change))
                .collect();
            // Revisions wrap: the oldest is the farthest behind the latest.
            waiting.sort_by_key(|(_, change)| std::cmp::Reverse(latest.wrapping_sub(change.rev)));
            let mut whole = true;
            for (number, change) in waiting {
                if c.reliable.droppable_room() < 1 + EFFECT_QUEUE_RESERVE {
                    whole = false;
                    break;
                }
                let (from, duration_ms) = change.reached(now);
                let Some(pkt) = c.reliable.enqueue(now, |event_id| Outbound::EffectValues {
                    event_id,
                    effect: number,
                    from,
                    to: change.to,
                    duration_ms,
                    moves: change.moves,
                }) else {
                    whole = false;
                    break;
                };
                out.push(Send::one(addr, pkt));
                c.sent_effect_values.insert(number, change.rev);
            }
            c.effects_seen = whole.then_some(latest);
        }
    }
}
