use super::*;

#[test]
fn a_feed_row_keeps_the_colors_its_players_had_when_it_was_added() {
    let row_colors = |sends: &[Send]| {
        sends
            .iter()
            .find_map(|s| match s.packet {
                Outbound::HudKillFeedAdd {
                    killer_color,
                    victim_color,
                    ..
                } => Some((killer_color, victim_color)),
                _ => None,
            })
            .expect("a feed row")
    };
    const OWNER: HudOwner = HudOwner(1);
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    s.api().set_player_color(PlayerId(0), Some(0xFF8000)).expect("known");

    let sends = s
        .api()
        .add_kill_feed(HudTarget::Root, OWNER, Some(PlayerId(0)), PlayerId(1), 24)
        .expect("valid");
    assert_eq!(row_colors(&sends), (0xFF8000, PLAYER_COLOR_DEFAULT));

    let sends = s
        .api()
        .add_kill_feed(HudTarget::Root, OWNER, None, PlayerId(0), 54)
        .expect("valid");
    assert_eq!(
        row_colors(&sends),
        (PLAYER_COLOR_DEFAULT, 0xFF8000),
        "no killer has no color"
    );

    s.api().set_player_color(PlayerId(0), Some(0x00FF00)).expect("known");
    let newcomer = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(3)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(3),
    );
    assert_eq!(
        row_colors(&newcomer),
        (0xFF8000, PLAYER_COLOR_DEFAULT),
        "the color of then"
    );
}

#[test]
fn set_ui_theme_enforces_every_limit() {
    let mut s = session();
    connect(&mut s, addr(1));
    let base = UiTheme::default();
    for (why, bad) in [
        ("rows", UiTheme { chat_rows: 0, ..base }),
        ("rows", UiTheme { chat_rows: 41, ..base }),
        ("size", UiTheme { font_size: 9, ..base }),
        ("size", UiTheme { font_size: 49, ..base }),
        ("font", UiTheme { font: 2, ..base }),
        (
            "feed style",
            UiTheme {
                style_kill_feed: 3,
                ..base
            },
        ),
        (
            "status style",
            UiTheme {
                style_status: 3,
                ..base
            },
        ),
        (
            "countdown style",
            UiTheme {
                style_countdown: 3,
                ..base
            },
        ),
        ("voice place", UiTheme { voice_place: 4, ..base }),
        (
            "width",
            UiTheme {
                chat_width: 0.05,
                ..base
            },
        ),
        (
            "width",
            UiTheme {
                chat_width: f32::INFINITY,
                ..base
            },
        ),
        ("opacity", UiTheme { opacity: 1.5, ..base }),
        ("glow", UiTheme { glow: -0.5, ..base }),
        ("glow", UiTheme { glow: f32::NAN, ..base }),
        (
            "line color",
            UiTheme {
                color_line: 0x0100_0000,
                ..base
            },
        ),
        (
            "color",
            UiTheme {
                color_panel: 0x0100_0000,
                ..base
            },
        ),
    ] {
        assert_eq!(s.api().set_ui_theme(bad), Err(ApiError::InvalidUiTheme), "{why}");
    }
    assert_eq!(s.api().ui_theme(), base, "a refused theme changes nothing");
}
