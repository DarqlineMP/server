use super::*;

fn label_at(pos: [f32; 3], attach: Attach) -> LabelParams {
    LabelParams {
        text: "shop".into(),
        color: 0x00FF00,
        pos,
        draw_distance: DEFAULT_LABEL_DRAW_DISTANCE,
        attach,
        viewer: None,
        scope: WorldScope::default(),
    }
}

#[test]
fn a_label_reads_back_what_was_set_until_it_is_removed() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    let mut api = s.api();
    let (label, _) = api.add_label(label_at([1.0, 2.0, 3.0], Attach::None)).expect("a label");
    let l = api.label(label).expect("there");
    assert_eq!((l.text.as_str(), l.color, l.pos), ("shop", 0x00FF00, [1.0, 2.0, 3.0]));

    api.set_label_text(label, "bank\nopen").expect("text");
    api.set_label_color(label, 0xFF0000).expect("color");
    api.set_label_position(label, [4.0, 5.0, 6.0]).expect("position");
    let l = api.label(label).expect("there");
    assert_eq!(
        (l.text.as_str(), l.color, l.pos, l.attach),
        ("bank\nopen", 0xFF0000, [4.0, 5.0, 6.0], Attach::None)
    );

    // An attached label keeps its offset as its position.
    let (on_player, _) = api
        .add_label(label_at([0.0, 0.0, 1.0], Attach::Player(0)))
        .expect("an attached label");
    let l = api.label(on_player).expect("there");
    assert_eq!((l.pos, l.attach), ([0.0, 0.0, 1.0], Attach::Player(0)));

    api.remove_label(label).expect("removed");
    assert!(api.label(label).is_none());
}

#[test]
fn a_blip_reads_back_its_style_and_place_until_it_is_removed() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    let mut api = s.api();
    let params = BlipParams {
        sprite: 7,
        color: 0x00FF00,
        pos: [1.0, 2.0, 3.0],
        attach: Attach::None,
        viewer: None,
        scope: WorldScope::default(),
        size: 1.0,
        pulse: false,
        short_range: false,
        draw_distance: None,
    };
    let (blip, _) = api.add_blip(params).expect("a blip");
    api.set_blip_color(blip, 0x0000FF).expect("color");
    api.set_blip_position(blip, [4.0, 5.0, 6.0]).expect("position");
    api.set_blip_size(blip, 2.0).expect("size");
    api.set_blip_pulse(blip, true).expect("pulse");
    api.set_blip_short_range(blip, true).expect("short range");
    api.set_blip_draw_distance(blip, Some(150.0)).expect("draw distance");
    let b = api.blip(blip).expect("there");
    assert_eq!(
        (
            b.sprite,
            b.color,
            b.pos,
            b.size,
            b.pulse,
            b.short_range,
            b.draw_distance
        ),
        (7, 0x0000FF, [4.0, 5.0, 6.0], 2.0, true, true, Some(150.0))
    );

    let (attached, _) = api
        .add_blip(BlipParams {
            sprite: 0,
            attach: Attach::Player(0),
            ..params
        })
        .expect("an attached blip");
    assert_eq!(api.blip(attached).expect("there").attach, Attach::Player(0));

    api.remove_blip(blip).expect("removed");
    assert!(api.blip(blip).is_none());
}

#[test]
fn an_objective_marker_reads_back_its_text_color_and_place_until_it_is_removed() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    let mut api = s.api();
    let (marker, _) = api
        .add_marker(MarkerParams {
            icon: 0,
            color: None,
            text: "Target".into(),
            pos: [1.0, 2.0, 3.0],
            attach: Attach::None,
            viewer: None,
            scope: WorldScope::default(),
        })
        .expect("a marker");
    let m = api.marker(marker).expect("there");
    assert_eq!((m.color, m.text.as_str(), m.pos), (None, "Target", [1.0, 2.0, 3.0]));

    api.set_marker_text(marker, "Drop").expect("text");
    api.set_marker_color(marker, Some(0xFF8800)).expect("color");
    api.set_marker_position(marker, [4.0, 5.0, 6.0]).expect("position");
    let m = api.marker(marker).expect("there");
    assert_eq!(
        (m.color, m.text.as_str(), m.pos),
        (Some(0xFF8800), "Drop", [4.0, 5.0, 6.0])
    );
    api.set_marker_color(marker, None).expect("the theme's color");
    assert_eq!(api.marker(marker).expect("there").color, None);

    api.remove_marker(marker).expect("removed");
    assert!(api.marker(marker).is_none());
}

#[test]
fn a_gang_zone_reads_back_its_area_colors_and_who_it_is_shown_to() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    let mut api = s.api();
    let (zone, _) = api
        .add_gang_zone(GangZoneParams {
            min: [1.0, 2.0],
            max: [3.0, 4.0],
            color: 0x00FF00,
            alpha: 64,
            visible: true,
            scope: WorldScope::default(),
        })
        .expect("a zone");
    let z = api.gang_zone(zone).expect("there");
    assert_eq!(
        (z.min, z.max, z.color, z.alpha, z.flash_color),
        ([1.0, 2.0], [3.0, 4.0], 0x00FF00, 64, None)
    );

    api.set_gang_zone_area(zone, [-10.0, -20.0], [10.0, 20.0])
        .expect("area");
    api.set_gang_zone_color(zone, 0x0000FF, None)
        .expect("color, same alpha");
    api.set_gang_zone_flash(zone, Some(0xFF0000)).expect("flash");
    let z = api.gang_zone(zone).expect("there");
    assert_eq!(
        (z.min, z.max, z.color, z.alpha, z.flash_color),
        ([-10.0, -20.0], [10.0, 20.0], 0x0000FF, 64, Some(0xFF0000))
    );
    api.set_gang_zone_flash(zone, None).expect("stop flashing");
    assert_eq!(api.gang_zone(zone).expect("there").flash_color, None);

    api.set_gang_zone_visible(zone, Some(PlayerId(1)), false)
        .expect("hidden from one");
    assert_eq!(api.gang_zone_shown(zone, PlayerId(0)), Ok(true));
    assert_eq!(api.gang_zone_shown(zone, PlayerId(1)), Ok(false));
    api.set_gang_zone_visible(zone, None, false)
        .expect("hidden from everyone");
    api.set_gang_zone_visible(zone, Some(PlayerId(0)), true)
        .expect("shown to one");
    assert_eq!(api.gang_zone_shown(zone, PlayerId(0)), Ok(true));
    assert_eq!(api.gang_zone_shown(zone, PlayerId(1)), Ok(false));
    assert_eq!(
        api.gang_zone_shown(zone, PlayerId(7)),
        Err(ApiError::PlayerNotFound(PlayerId(7)))
    );

    api.remove_gang_zone(zone).expect("removed");
    assert!(api.gang_zone(zone).is_none());
    assert_eq!(
        api.gang_zone_shown(zone, PlayerId(0)),
        Err(ApiError::GangZoneNotFound(zone))
    );
}
