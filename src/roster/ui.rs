//! Dialogs, menus, offers, tables, the UI theme and the HUD on each client.

use super::*;

/// Why a table update did not go out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableUpdateError {
    NotOpen,
    QueueFull,
}

pub(super) fn open_table_dialog(id: u32, rev: u32, content: &TableContent) -> OpenDialog {
    OpenDialog {
        id,
        kind: DIALOG_TABLE,
        items: content.rows.len() as u16, // <= MAX_TABLE_ROWS
        has_button2: content.button2[0] != 0,
        rev,
    }
}

/// The texts of an offer's card.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OfferContent {
    pub title: [u8; DIALOG_TITLE_LEN],
    pub text: [u8; OFFER_TEXT_LEN],
    pub accept: [u8; DIALOG_BUTTON_LEN],
    pub decline: [u8; DIALOG_BUTTON_LEN],
}

// Every item of a level, then the commit, whose event id comes back. All or nothing, as a table is: a level cut short would
// never show.
pub(super) fn enqueue_menu_level(
    reliable: &mut ReliableEndpoint<Outbound>,
    menu_id: u32,
    level: &MenuLevel,
    selected: u16,
    nested: bool,
    now: Instant,
) -> Option<(u32, Vec<Outbound>)> {
    let chunks = table_row_chunks(&[], &level.wire);
    if reliable.droppable_room() < chunks.len() + 1 {
        return None;
    }
    let mut packets = Vec::with_capacity(chunks.len() + 1);
    for chunk in chunks {
        packets.push(reliable.enqueue(now, |event_id| Outbound::MenuItems {
            event_id,
            menu_id,
            first_item: chunk.first_row,
            item_count: chunk.row_count,
            body: Box::new(chunk.body),
        })?);
    }
    let mut commit = 0;
    packets.push(reliable.enqueue(now, |event_id| {
        commit = event_id;
        Outbound::MenuShow {
            event_id,
            menu_id,
            items: level.wire.len() as u16, // <= MAX_MENU_ITEMS
            selected,
            nested,
            title: level.title,
        }
    })?);
    Some((commit, packets))
}

// The rows that differ from `old`, then the commit. All or nothing: a version cut short would stall the client's staging,
// so the whole of it is checked against the droppable room and a table can never overflow the lane.
pub(super) fn enqueue_table(
    reliable: &mut ReliableEndpoint<Outbound>,
    dialog_id: u32,
    rev: u32,
    passive: bool,
    old: &[Vec<u8>],
    content: &TableContent,
    now: Instant,
) -> Option<Vec<Outbound>> {
    let chunks = table_row_chunks(old, &content.rows);
    if reliable.droppable_room() < chunks.len() + 1 {
        return None;
    }
    let mut packets = Vec::with_capacity(chunks.len() + 1);
    for chunk in chunks {
        packets.push(reliable.enqueue(now, |event_id| Outbound::DialogTableRows {
            event_id,
            dialog_id,
            rev,
            first_row: chunk.first_row,
            row_count: chunk.row_count,
            columns: content.columns,
            body: Box::new(chunk.body),
        })?);
    }
    packets.push(reliable.enqueue(now, |event_id| Outbound::DialogTable {
        event_id,
        dialog_id,
        rev,
        passive,
        columns: content.columns,
        rows: content.rows.len() as u16, // <= MAX_TABLE_ROWS
        title: content.title,
        button1: content.button1,
        button2: content.button2,
        align: content.align,
        column_titles: Box::new(content.column_titles),
    })?);
    Some(packets)
}

// A new version of a table on the screen. The same content is no version at all: an answer in flight stays good. New
// columns change what every row means to the client, so all rows go again.
pub(super) fn update_shown_table(
    reliable: &mut ReliableEndpoint<Outbound>,
    shown: &mut ShownTable,
    passive: bool,
    content: TableContent,
    now: Instant,
) -> Result<Vec<Outbound>, TableUpdateError> {
    if shown.content == content {
        return Ok(Vec::new());
    }
    let rev = shown.rev.checked_add(1).unwrap_or(1);
    let old: &[Vec<u8>] = if shown.content.columns == content.columns {
        &shown.content.rows
    } else {
        &[]
    };
    let packets =
        enqueue_table(reliable, shown.id, rev, passive, old, &content, now).ok_or(TableUpdateError::QueueFull)?;
    shown.rev = rev;
    shown.content = content;
    Ok(packets)
}

impl Roster {
    /// Opens a dialog on the player's client, replacing the open one. The caller validates the fields. Critical: a
    /// dropped show would leave the script waiting for an answer that cannot come.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_dialog(
        &mut self,
        id: u32,
        kind: u8,
        items: u16,
        title: [u8; DIALOG_TITLE_LEN],
        button1: [u8; DIALOG_BUTTON_LEN],
        button2: [u8; DIALOG_BUTTON_LEN],
        body: [u8; DIALOG_BODY_LEN],
    ) -> Option<(u32, Send)> {
        let dialog_id = self.next_dialog_id;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let pkt = c.reliable.enqueue_critical(self.now, |event_id| Outbound::DialogShow {
            event_id,
            dialog_id,
            kind,
            title,
            button1,
            button2,
            body: Box::new(body),
        })?;
        c.dialog = Some(OpenDialog {
            id: dialog_id,
            kind,
            items,
            has_button2: button2[0] != 0,
            rev: 0,
        });
        c.modal_table = None;
        c.modal_form = None;
        self.next_dialog_id = self.next_dialog_id.checked_add(1).unwrap_or(1);
        Some((dialog_id, Send::one(addr, pkt)))
    }

    /// Opens a form as the player's modal dialog, replacing the open one. Critical, as a dialog is.
    pub(crate) fn show_form(&mut self, id: u32, content: FormContent) -> Option<(u32, Send)> {
        let dialog_id = self.next_dialog_id;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let pkt = c.reliable.enqueue_critical(self.now, |event_id| Outbound::DialogForm {
            event_id,
            dialog_id,
            count: content.fields.len() as u8, // <= MAX_FORM_FIELDS
            title: content.title,
            button1: content.button1,
            button2: content.button2,
            body: Box::new(content.body),
        })?;
        c.dialog = Some(OpenDialog {
            id: dialog_id,
            kind: DIALOG_FORM,
            items: 0,
            has_button2: content.button2[0] != 0,
            rev: 0,
        });
        c.modal_table = None;
        c.modal_form = Some(content.fields);
        self.next_dialog_id = self.next_dialog_id.checked_add(1).unwrap_or(1);
        Some((dialog_id, Send::one(addr, pkt)))
    }

    /// Opens a table as the player's modal dialog, replacing the open one. None if the player is gone or the queue has no
    /// room: nothing was sent then and the open dialog stays.
    pub(crate) fn show_table_dialog(&mut self, id: u32, content: TableContent) -> Option<(u32, Vec<Send>)> {
        let dialog_id = self.next_dialog_id;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let packets = enqueue_table(&mut c.reliable, dialog_id, 1, false, &[], &content, self.now)?;
        c.dialog = Some(open_table_dialog(dialog_id, 1, &content));
        c.modal_form = None;
        c.modal_table = Some(ShownTable {
            id: dialog_id,
            rev: 1,
            content,
        });
        self.next_dialog_id = self.next_dialog_id.checked_add(1).unwrap_or(1);
        Some((dialog_id, Send::each(addr, packets)))
    }

    /// Puts new content into the open table dialog `dialog_id`. An answer to the old version is refused from now on.
    pub(crate) fn update_table_dialog(
        &mut self,
        id: u32,
        dialog_id: u32,
        content: TableContent,
    ) -> Result<Vec<Send>, TableUpdateError> {
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(TableUpdateError::NotOpen)?;
        let shown = c
            .modal_table
            .as_mut()
            .filter(|t| t.id == dialog_id)
            .ok_or(TableUpdateError::NotOpen)?;
        let packets = update_shown_table(&mut c.reliable, shown, false, content, self.now)?;
        c.dialog = Some(open_table_dialog(shown.id, shown.rev, &shown.content));
        Ok(Send::each(addr, packets))
    }

    /// Shows a passive table, replacing the passive one on the screen. None if the player is gone or the queue has no room.
    pub(crate) fn show_passive_table(&mut self, id: u32, content: TableContent) -> Option<(u32, Vec<Send>)> {
        let dialog_id = self.next_dialog_id;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let packets = enqueue_table(&mut c.reliable, dialog_id, 1, true, &[], &content, self.now)?;
        c.passive_table = Some(ShownTable {
            id: dialog_id,
            rev: 1,
            content,
        });
        self.next_dialog_id = self.next_dialog_id.checked_add(1).unwrap_or(1);
        Some((dialog_id, Send::each(addr, packets)))
    }

    /// Puts new content into the passive table `dialog_id`.
    pub(crate) fn update_passive_table(
        &mut self,
        id: u32,
        dialog_id: u32,
        content: TableContent,
    ) -> Result<Vec<Send>, TableUpdateError> {
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(TableUpdateError::NotOpen)?;
        let shown = c
            .passive_table
            .as_mut()
            .filter(|t| t.id == dialog_id)
            .ok_or(TableUpdateError::NotOpen)?;
        Ok(Send::each(
            addr,
            update_shown_table(&mut c.reliable, shown, true, content, self.now)?,
        ))
    }

    /// Takes the passive table off the screen (only `dialog_id`, when given); None if there is nothing to close.
    pub(crate) fn hide_passive_table(&mut self, id: u32, dialog_id: Option<u32>) -> Option<Send> {
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let open = c
            .passive_table
            .as_ref()
            .filter(|t| dialog_id.is_none_or(|want| want == t.id))?
            .id;
        let pkt = c.reliable.enqueue_critical(self.now, |event_id| Outbound::DialogHide {
            event_id,
            dialog_id: open,
        })?;
        c.passive_table = None;
        Some(Send::one(addr, pkt))
    }

    /// The id of the player's passive table on the screen.
    pub(crate) fn passive_table_of(&self, id: u32) -> Option<u32> {
        self.clients
            .by_id(id)
            .and_then(|c| c.passive_table.as_ref())
            .map(|t| t.id)
    }

    /// Closes the player's open dialog (only `dialog_id`, when given); None if there is nothing to close.
    pub(crate) fn hide_dialog(&mut self, id: u32, dialog_id: Option<u32>) -> Option<Send> {
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let open = c.dialog.filter(|d| dialog_id.is_none_or(|want| want == d.id))?;
        let pkt = c.reliable.enqueue_critical(self.now, |event_id| Outbound::DialogHide {
            event_id,
            dialog_id: open.id,
        })?;
        c.dialog = None;
        c.modal_table = None;
        c.modal_form = None;
        Some(Send::one(addr, pkt))
    }

    /// Whether `dialog_id` is the open dialog of the player.
    pub(crate) fn dialog_is_open(&self, id: u32, dialog_id: u32) -> bool {
        self.clients
            .by_id(id)
            .is_some_and(|c| c.dialog.is_some_and(|d| d.id == dialog_id))
    }

    /// Takes an answer to the connection's open dialog: it closes the dialog, so one show gets one answer. Returns the
    /// player, the kind of the dialog answered and, for a table, the packet that closes it: a client keeps a table up
    /// until told, because an answer to a version just replaced is refused and the table has to stay.
    pub(crate) fn accept_dialog_response(
        &mut self,
        addr: SocketAddr,
        dialog_id: u32,
        rev: u32,
        button: u8,
        item: u16,
        text_len: usize,
    ) -> Result<(u32, u8, Option<Send>), DialogResponseError> {
        let c = self.clients.get_mut(&addr).ok_or(DialogResponseError::NotOpen)?;
        let open = c
            .dialog
            .filter(|d| d.id == dialog_id)
            .ok_or(DialogResponseError::NotOpen)?;
        open.check(rev, button, item, text_len)?;
        c.dialog = None;
        c.modal_table = None;
        let close = (open.kind == DIALOG_TABLE)
            .then(|| {
                c.reliable
                    .enqueue_critical(self.now, |event_id| Outbound::DialogHide { event_id, dialog_id })
            })
            .flatten();
        Ok((c.player.id, open.kind, close.map(|packet| Send::one(addr, packet))))
    }

    /// Takes an answer to the connection's open form: it closes the form, so one show gets one answer. Returns the player
    /// and the values, none on the second button. The client closes a form itself once it has answered.
    pub(crate) fn accept_form_response(
        &mut self,
        addr: SocketAddr,
        dialog_id: u32,
        button: u8,
        count: u8,
        values: &[u8],
    ) -> Result<(u32, Option<FormAnswer>), DialogResponseError> {
        let c = self.clients.get_mut(&addr).ok_or(DialogResponseError::NotOpen)?;
        let open = c
            .dialog
            .filter(|d| d.id == dialog_id)
            .ok_or(DialogResponseError::NotOpen)?;
        let fields = c.modal_form.as_ref().ok_or(DialogResponseError::Kind)?;
        if button > u8::from(open.has_button2) {
            return Err(DialogResponseError::Button);
        }
        let answers = if button == 0 {
            Some(parse_form_values(fields, count, values)?)
        } else {
            if count != 0 || values.iter().any(|&b| b != 0) {
                return Err(DialogResponseError::Value);
            }
            None
        };
        c.dialog = None;
        c.modal_form = None;
        Ok((c.player.id, answers))
    }

    /// Puts a menu on the player's screen at its root, replacing the open one. None if the player is gone or the queue has
    /// no room: nothing was sent then and the open menu stays.
    pub(crate) fn show_menu(&mut self, id: u32, root: MenuLevel) -> Option<(u32, Vec<Send>)> {
        let menu_id = self.next_menu_id;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let (level_event, packets) = enqueue_menu_level(&mut c.reliable, menu_id, &root, 0, false, self.now)?;
        c.menu = Some(OpenMenu {
            id: menu_id,
            level_id: menu_id,
            level_event,
            root,
            path: Vec::new(),
            hovered: None,
        });
        self.next_menu_id = menu_id.checked_add(1).unwrap_or(1);
        Some((menu_id, Send::each(addr, packets)))
    }

    /// Closes the player's open menu (only `menu_id`, when given); None if there is nothing to close.
    pub(crate) fn hide_menu(&mut self, id: u32, menu_id: Option<u32>) -> Option<Send> {
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let level_id = c
            .menu
            .as_ref()
            .filter(|m| menu_id.is_none_or(|want| want == m.id))?
            .level_id;
        let pkt = c.reliable.enqueue_critical(self.now, |event_id| Outbound::MenuHide {
            event_id,
            menu_id: level_id,
        })?;
        c.menu = None;
        Some(Send::one(addr, pkt))
    }

    /// Whether `menu_id` is the open menu of the player.
    pub(crate) fn menu_is_open(&self, id: u32, menu_id: u32) -> bool {
        self.clients
            .by_id(id)
            .is_some_and(|c| c.menu.as_ref().is_some_and(|m| m.id == menu_id))
    }

    /// Takes a move, a pick or a step back in the connection's open menu. Returns the player, the menu's handle, what
    /// happened and the packets it takes on the client's screen.
    pub(crate) fn accept_menu_input(
        &mut self,
        addr: SocketAddr,
        menu_id: u32,
        action: u8,
        item: u16,
    ) -> Result<(u32, u32, MenuOutcome, Vec<Send>), MenuInputError> {
        let now = self.now;
        let next_level_id = self.next_menu_id;
        let c = self.clients.get_mut(&addr).ok_or(MenuInputError::NotOpen)?;
        let player = c.player.id;
        let menu = c
            .menu
            .as_mut()
            .filter(|m| m.level_id == menu_id)
            .ok_or(MenuInputError::NotOpen)?;
        let handle = menu.id;
        let level_acked = c.reliable.acked(menu.level_event);
        let entry = menu.level().entries.get(usize::from(item));
        let (outcome, level_event, packets) = match action {
            MENU_INPUT_HOVER => {
                let name = entry.ok_or(MenuInputError::Item)?.name.clone();
                if menu.hovered == Some(item) {
                    return Err(MenuInputError::SameItem);
                }
                menu.hovered = Some(item);
                return Ok((player, handle, MenuOutcome::Hover(name), Vec::new()));
            }
            MENU_INPUT_SELECT => {
                let entry = entry.ok_or(MenuInputError::Item)?;
                if entry.disabled {
                    return Err(MenuInputError::Disabled);
                }
                let Some(level) = &entry.submenu else {
                    return Ok((player, handle, MenuOutcome::Select(entry.name.clone()), Vec::new()));
                };
                if !level_acked {
                    return Err(MenuInputError::Unacked);
                }
                let (level_event, packets) =
                    enqueue_menu_level(&mut c.reliable, next_level_id, level, 0, true, self.now)
                        .ok_or(MenuInputError::QueueFull)?;
                menu.path.push(item);
                (MenuOutcome::Moved, level_event, packets)
            }
            MENU_INPUT_BACK => {
                if item != MENU_NO_ITEM {
                    return Err(MenuInputError::Item);
                }
                if !level_acked && !menu.path.is_empty() {
                    return Err(MenuInputError::Unacked);
                }
                let Some(parent_item) = menu.path.pop() else {
                    let close = c
                        .reliable
                        .enqueue_critical(self.now, |event_id| Outbound::MenuHide { event_id, menu_id })
                        .ok_or(MenuInputError::QueueFull)?;
                    c.menu = None;
                    return Ok((player, handle, MenuOutcome::Closed, vec![Send::one(addr, close)]));
                };
                let nested = !menu.path.is_empty();
                let Some((level_event, packets)) =
                    enqueue_menu_level(&mut c.reliable, next_level_id, menu.level(), parent_item, nested, now)
                else {
                    menu.path.push(parent_item);
                    return Err(MenuInputError::QueueFull);
                };
                (MenuOutcome::Moved, level_event, packets)
            }
            _ => return Err(MenuInputError::Action),
        };
        menu.level_id = next_level_id;
        menu.level_event = level_event;
        menu.hovered = None;
        self.next_menu_id = next_level_id.checked_add(1).unwrap_or(1);
        Ok((player, handle, outcome, Send::each(addr, packets)))
    }

    /// Puts an offer on the player's screen. An open one, even past its time, refuses it: `expire_offers` has yet to tell
    /// its resource.
    pub(crate) fn show_offer(
        &mut self,
        id: u32,
        duration_ms: u32,
        content: OfferContent,
    ) -> Result<(u32, Send), OfferShowError> {
        let offer_id = self.next_offer_id;
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(OfferShowError::NoPlayer)?;
        if c.offer.is_some() {
            return Err(OfferShowError::Busy);
        }
        let now = self.now;
        let packet = c
            .reliable
            .enqueue(now, |event_id| Outbound::OfferShow {
                event_id,
                offer_id,
                remaining_ms: duration_ms,
                title: content.title,
                text: Box::new(content.text),
                accept: content.accept,
                decline: content.decline,
            })
            .ok_or(OfferShowError::QueueFull)?;
        let until = now + Duration::from_millis(u64::from(duration_ms));
        c.offer = Some(OpenOffer { id: offer_id, until });
        self.offer_deadlines.set(id, until);
        self.next_offer_id = offer_id.checked_add(1).unwrap_or(1);
        Ok((offer_id, Send::one(addr, packet)))
    }

    /// Takes down the player's open offer (only `offer_id`, when given); None if there is nothing to take down.
    pub(crate) fn hide_offer(&mut self, id: u32, offer_id: Option<u32>) -> Option<Send> {
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let open = c.offer.filter(|o| offer_id.is_none_or(|want| want == o.id))?;
        let pkt = c.reliable.enqueue_critical(self.now, |event_id| Outbound::OfferHide {
            event_id,
            offer_id: open.id,
        })?;
        c.offer = None;
        Some(Send::one(addr, pkt))
    }

    pub(crate) fn offer_is_open(&self, id: u32, offer_id: u32) -> bool {
        self.clients
            .by_id(id)
            .is_some_and(|c| c.offer.is_some_and(|o| o.id == offer_id))
    }

    /// Whether the resource that showed the offer has still to hear of it: it is open, or it ended and waits its turn.
    pub(crate) fn offer_is_pending(&self, id: u32, offer_id: u32) -> bool {
        self.offer_is_open(id, offer_id)
            || self
                .events
                .iter()
                .any(|e| matches!(e, GameEvent::Offer(o) if o.player == PlayerId(id) && o.offer == OfferId(offer_id)))
    }

    /// Takes the connection's answer to its open offer. The client took the card down itself, so nothing goes back. An
    /// answer past the time is the client's clock against the server's: `expire_offers` ends that offer.
    pub(crate) fn accept_offer_response(
        &mut self,
        addr: SocketAddr,
        offer_id: u32,
        accept: u8,
        now: Instant,
    ) -> Result<(), OfferResponseError> {
        let c = self.clients.get_mut(&addr).ok_or(OfferResponseError::NotOpen)?;
        let open = c
            .offer
            .filter(|o| o.id == offer_id)
            .ok_or(OfferResponseError::NotOpen)?;
        if now >= open.until {
            return Err(OfferResponseError::Expired);
        }
        if accept > 1 {
            return Err(OfferResponseError::Value);
        }
        c.offer = None;
        let answer = if accept == 1 {
            OfferAnswer::Accept
        } else {
            OfferAnswer::Decline
        };
        self.events.push(
            self.now,
            GameEvent::Offer(OfferEvent {
                player: PlayerId(c.player.id),
                offer: OfferId(open.id),
                answer,
            }),
        );
        Ok(())
    }

    /// Ends the offers whose time is up; returns what takes them off the screens.
    pub(crate) fn expire_offers(&mut self, now: Instant) -> Vec<Send> {
        let mut sends = Vec::new();
        while let Some(player) = self.offer_deadlines.pop_due(now) {
            // An offer answered or taken down before its time is no longer open.
            let Some((&addr, c)) = self.clients.entry_by_id_mut(player) else {
                continue;
            };
            let Some(open) = c.offer.filter(|o| now >= o.until) else {
                continue;
            };
            c.offer = None;
            self.events.push(
                self.now,
                GameEvent::Offer(OfferEvent {
                    player: PlayerId(c.player.id),
                    offer: OfferId(open.id),
                    answer: OfferAnswer::Timeout,
                }),
            );
            // A full critical lane ends the connection anyway; the time is up whatever its client shows.
            sends.extend(
                c.reliable
                    .enqueue_critical(now, |event_id| Outbound::OfferHide {
                        event_id,
                        offer_id: open.id,
                    })
                    .map(|pkt| Send::one(addr, pkt)),
            );
        }
        sends
    }

    /// The current built-in UI theme.
    pub(crate) fn ui_theme(&self) -> UiTheme {
        self.ui_theme
    }

    /// Stores `theme` (validated by the facade) and sends it to everyone.
    pub(crate) fn set_ui_theme(&mut self, theme: UiTheme) -> Vec<Send> {
        self.ui_theme = theme;
        let now = self.now;
        self.clients
            .iter_mut()
            .filter_map(|(&addr, c)| {
                // Critical: a dropped change leaves the client's UI off the server's for the rest of the session.
                let pkt = c
                    .reliable
                    .enqueue_critical(now, |event_id| Outbound::UiTheme { event_id, theme })?;
                Some(Send::one(addr, pkt))
            })
            .collect()
    }

    /// `UiTheme` for one player after its connect; a client starts at the default, so the default is not sent.
    pub(crate) fn send_ui_theme(&mut self, id: u32) -> Option<Send> {
        let theme = self.ui_theme;
        if theme == UiTheme::default() {
            return None;
        }
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::UiTheme { event_id, theme })?;
        Some(Send::one(addr, pkt))
    }

    /// Applies one HUD write to its target and returns what to send. None if the player is gone.
    pub(crate) fn write_hud(
        &mut self,
        target: HudTarget,
        write: impl Fn(&mut HudState, Instant) -> Vec<HudPacket>,
    ) -> Option<Vec<Send>> {
        let now = self.now;
        let mut sends = Vec::new();
        match target {
            HudTarget::Root => {
                write(&mut self.hud_root, now);
                for (&addr, c) in self.clients.iter_mut() {
                    let packets = write(&mut c.hud, now);
                    enqueue_hud(addr, c, packets, now, &mut sends);
                }
            }
            HudTarget::Player(id) => {
                let (&addr, c) = self.clients.entry_by_id_mut(id)?;
                let packets = write(&mut c.hud, now);
                enqueue_hud(addr, c, packets, now, &mut sends);
            }
        }
        Some(sends)
    }

    /// The components of the game's HUD hidden for the target. None if the player is gone.
    pub(crate) fn game_hud_hidden(&self, target: HudTarget) -> Option<u16> {
        match target {
            HudTarget::Root => Some(self.hud_root.game_hud_hidden()),
            HudTarget::Player(id) => self.clients.entry_by_id(id).map(|(_, c)| c.hud.game_hud_hidden()),
        }
    }

    /// The HUD of the root for one player after its connect. Runs before any script can write to the newcomer.
    pub(crate) fn send_hud_snapshot(&mut self, id: u32) -> Vec<Send> {
        let now = self.now;
        let root = self.hud_root.clone();
        let packets = root.snapshot(now);
        let mut sends = Vec::new();
        if let Some((&addr, c)) = self.clients.entry_by_id_mut(id) {
            c.hud = root;
            enqueue_hud(addr, c, packets, now, &mut sends);
        }
        sends
    }

    /// Takes down the HUD entries `owner` still holds, in the root and on every connection.
    pub(crate) fn remove_hud_owner(&mut self, owner: HudOwner) -> Vec<Send> {
        self.write_hud(HudTarget::Root, |state, now| state.remove_owner(owner, now))
            .unwrap_or_default()
    }
}
